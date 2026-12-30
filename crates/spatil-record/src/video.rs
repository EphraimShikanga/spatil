//! Pictures into video: takes them as they come and gives H.264 packets. Knows of no file.

use std::ffi::{CStr, CString, c_int};
use std::path::Path;
use std::ptr;

use crate::av::{self, Buffer, Codec, Error, Frame, Owned, Packet, ffi, ok, taken};

/// The time base of its packets.
pub const TICKS: i32 = 90_000;
/// H.264's own limit in hardware, and more than any phone plays.
const LARGEST: u32 = 4096;
/// How far apart pictures that can be shown by themselves may be, if nobody asks for one.
const MOST_BETWEEN_KEYS: c_int = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Intel's and AMD's encoder, through VA-API.
    Graphics,
    /// NVIDIA's encoder.
    Nvidia,
    Processor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Where a picture's pixels are, four bytes each: blue, green, red, nothing.
#[derive(Clone, Copy)]
pub enum Pixels {
    Graphics(*const ffi::AVDRMFrameDescriptor),
    Memory(*mut u8, usize),
}

#[derive(Clone, Copy)]
pub struct Picture {
    pub size: (u32, u32),
    pub pixels: Pixels,
}

#[derive(Clone, Copy, Debug)]
pub struct Wanted {
    /// The part of the picture to take; None: all of it.
    pub part: Option<Rect>,
    pub fps: u32,
    /// H.264's quantiser: lower is sharper and larger.
    pub quality: u8,
}

pub struct Encoder {
    kind: Kind,
    wanted: Wanted,
    chip: Option<Chip>,
    way_in: WayIn,
    codec: Codec,
    packet: Packet,
}

/// One connection to the chip for as long as the encoder lives: it can't see pictures of another.
struct Chip {
    pictures: Buffer,
    video: Buffer,
}

/// From a picture as it is to one the encoder takes: cut out, scaled, in video's colours.
struct WayIn {
    from: (u32, u32),
    // Before the graph that uses them.
    source: *mut ffi::AVFilterContext,
    sink: *mut ffi::AVFilterContext,
    _graph: Owned<ffi::AVFilterGraph>,
    frames: Option<Buffer>,
}

// SAFETY: the two pointers are parts of `graph`, which moves along.
unsafe impl Send for WayIn {}

impl Encoder {
    /// `node`: the render node of the chip that draws the pictures, for `Kind::Graphics`.
    pub fn open(kind: Kind, node: Option<&Path>, from: (u32, u32), wanted: Wanted) -> Result<Self, Error> {
        let chip = match (kind, node) {
            (Kind::Graphics, Some(node)) => Some(Chip::open(node)?),
            (Kind::Graphics, None) => return Err(Error::new("no graphics chip", -libc::ENODEV)),
            _ => None,
        };
        let out = fitted(part_of(from, wanted.part), (LARGEST, LARGEST));
        let way_in = WayIn::new(kind, chip.as_ref(), from, wanted.part, out)?;
        let codec = open_codec(kind, &way_in, out, wanted)?;
        Ok(Self { kind, wanted, chip, way_in, codec, packet: av::packet()? })
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn size(&self) -> (u32, u32) {
        (self.codec.width as u32, self.codec.height as u32)
    }

    pub fn codec(&self) -> &Codec {
        &self.codec
    }

    /// `at` in `TICKS`, always later than the one before. `key`: it can be shown by itself.
    /// The picture is in use until the next one has been given.
    pub fn give(
        &mut self,
        picture: &Picture,
        at: i64,
        key: bool,
        out: &mut dyn FnMut(&mut Packet) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if picture.size != self.way_in.from {
            // A window that changed its size: the video keeps its own.
            self.way_in = WayIn::new(self.kind, self.chip.as_ref(), picture.size, self.wanted.part, self.size())?;
        }
        let mut frame = self.way_in.wrap(picture)?;
        frame.pts = at;
        let mut ready = av::frame()?;
        // SAFETY: both ends belong to the graph, and the frames are ours.
        unsafe {
            ok(ffi::av_buffersrc_add_frame(self.way_in.source, frame.as_ptr()), "converting a picture")?;
            while taken(ffi::av_buffersink_get_frame(self.way_in.sink, ready.as_ptr()), "converting a picture")? {
                ready.pict_type = if key { ffi::AVPictureType_AV_PICTURE_TYPE_I } else { 0 };
                av::encode(&mut self.codec, Some(&ready), &mut self.packet, out)?;
                ffi::av_frame_unref(ready.as_ptr());
            }
        }
        Ok(())
    }

    /// Hands on what the encoder still holds.
    pub fn finish(&mut self, out: &mut dyn FnMut(&mut Packet) -> Result<(), Error>) -> Result<(), Error> {
        av::encode(&mut self.codec, None, &mut self.packet, out)
    }
}

/// Whether `kind` really turns this picture into video here. A driver can say yes to every question
/// and fail at the first picture, which must not happen after a file was begun.
pub fn works(kind: Kind, node: Option<&Path>, picture: &Picture, wanted: Wanted) -> Result<(), Error> {
    let mut encoder = Encoder::open(kind, node, picture.size, wanted)?;
    let mut bytes = 0;
    let mut count = |packet: &mut Packet| {
        bytes += packet.size;
        Ok(())
    };
    for at in 0..2 {
        encoder.give(picture, at * 3000, at == 0, &mut count)?;
    }
    encoder.finish(&mut count)?;
    if bytes > 0 { Ok(()) } else { Err(Error::new("the encoder gave nothing", -libc::EIO)) }
}

fn open_codec(kind: Kind, way_in: &WayIn, (w, h): (u32, u32), wanted: Wanted) -> Result<Codec, Error> {
    let (name, format) = match kind {
        Kind::Graphics => (c"h264_vaapi", ffi::AVPixelFormat_AV_PIX_FMT_VAAPI),
        Kind::Nvidia => (c"h264_nvenc", ffi::AVPixelFormat_AV_PIX_FMT_NV12),
        Kind::Processor => (c"libx264", ffi::AVPixelFormat_AV_PIX_FMT_YUV420P),
    };
    let mut codec = av::encoder(name).ok_or(Error::new("this ffmpeg has no such encoder", -libc::ENOSYS))?;
    codec.width = w as c_int;
    codec.height = h as c_int;
    codec.pix_fmt = format;
    codec.time_base = ffi::AVRational { num: 1, den: TICKS };
    codec.framerate = ffi::AVRational { num: wanted.fps as c_int, den: 1 };
    codec.sample_aspect_ratio = ffi::AVRational { num: 1, den: 1 };
    codec.gop_size = MOST_BETWEEN_KEYS;
    codec.max_b_frames = 0;
    codec.flags |= ffi::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
    codec.color_range = ffi::AVColorRange_AVCOL_RANGE_MPEG;
    codec.colorspace = ffi::AVColorSpace_AVCOL_SPC_BT709;
    codec.color_primaries = ffi::AVColorPrimaries_AVCOL_PRI_BT709;
    codec.color_trc = ffi::AVColorTransferCharacteristic_AVCOL_TRC_BT709;
    if kind == Kind::Graphics {
        // SAFETY: the sink is configured, and its reference is copied.
        codec.hw_frames_ctx = unsafe { ffi::av_buffer_ref(ffi::av_buffersink_get_hw_frames_ctx(way_in.sink)) };
    }
    let quality = CString::new(wanted.quality.to_string()).unwrap();
    let options: &[(&CStr, &CStr)] = match kind {
        Kind::Graphics => &[(c"rc_mode", c"CQP"), (c"qp", &quality), (c"profile", c"high")],
        Kind::Nvidia => &[(c"rc", c"constqp"), (c"qp", &quality), (c"profile", c"high"), (c"forced-idr", c"1")],
        Kind::Processor => &[(c"preset", c"superfast"), (c"crf", &quality), (c"profile", c"high"), (c"forced-idr", c"1")],
    };
    av::open(&mut codec, options)?;
    Ok(codec)
}

impl Chip {
    fn open(node: &Path) -> Result<Self, Error> {
        use std::os::unix::ffi::OsStrExt;
        let node = CString::new(node.as_os_str().as_bytes()).map_err(|_| Error::new("the graphics chip's name", -libc::EINVAL))?;
        let (drm, vaapi) = (ffi::AVHWDeviceType_AV_HWDEVICE_TYPE_DRM, ffi::AVHWDeviceType_AV_HWDEVICE_TYPE_VAAPI);
        let (mut pictures, mut video) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: the name ends with a zero; each device is ours if its call says so.
        unsafe {
            ok(ffi::av_hwdevice_ctx_create(&mut pictures, drm, node.as_ptr(), ptr::null_mut(), 0), "opening the graphics chip")?;
            let pictures = Owned::new(pictures, ffi::av_buffer_unref, "the graphics chip")?;
            ok(ffi::av_hwdevice_ctx_create_derived(&mut video, vaapi, pictures.as_ptr(), 0), "opening the graphics chip for video")?;
            Ok(Self { pictures, video: Owned::new(video, ffi::av_buffer_unref, "the graphics chip")? })
        }
    }
}

fn part_of(from: (u32, u32), part: Option<Rect>) -> (u32, u32) {
    let part = cut(from, part);
    (part.w, part.h)
}

/// `part` within a picture of `from`, with even sides, which video's colours need.
fn cut((w, h): (u32, u32), part: Option<Rect>) -> Rect {
    let part = part.unwrap_or(Rect { x: 0, y: 0, w, h });
    let (x, y) = (part.x.min(w.saturating_sub(2)), part.y.min(h.saturating_sub(2)));
    Rect { x, y, w: (part.w.min(w - x) & !1).max(2), h: (part.h.min(h - y) & !1).max(2) }
}

/// The largest even size of the same shape inside `room`; never larger than it was.
fn fitted((w, h): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    if w <= room.0 && h <= room.1 {
        return (w, h);
    }
    let scale = (f64::from(room.0) / f64::from(w)).min(f64::from(room.1) / f64::from(h));
    let side = |length: u32| ((f64::from(length) * scale) as u32 & !1).max(2);
    (side(w), side(h))
}

/// The filters from a picture of `from` to one of exactly `out`.
fn filters(kind: Kind, from: (u32, u32), part: Option<Rect>, out: (u32, u32)) -> String {
    let part = cut(from, part);
    let (w, h) = fitted((part.w, part.h), out);
    let (x, y) = (((out.0 - w) / 2) & !1, ((out.1 - h) / 2) & !1);
    let colours = "out_color_matrix=bt709:out_range=tv";
    let crop = format!("crop={}:{}:{}:{}", part.w, part.h, part.x, part.y);
    let (mut line, pad) = match kind {
        Kind::Graphics => (
            // Intel's driver uses the old colours of television unless all three are named.
            format!(
                "hwmap,format=vaapi,{crop},scale_vaapi=w={w}:h={h}:format=nv12:{colours}\
                 :out_color_primaries=bt709:out_color_transfer=bt709"
            ),
            "pad_vaapi",
        ),
        Kind::Nvidia => (format!("{crop},scale={w}:{h}:{colours},format=nv12"), "pad"),
        Kind::Processor => (format!("{crop},scale={w}:{h}:{colours},format=yuv420p"), "pad"),
    };
    if (w, h) != out {
        line += &format!(",{pad}=w={}:h={}:x={x}:y={y}", out.0, out.1);
    }
    line
}

impl WayIn {
    fn new(
        kind: Kind,
        chip: Option<&Chip>,
        from: (u32, u32),
        part: Option<Rect>,
        out: (u32, u32),
    ) -> Result<Self, Error> {
        let frames = chip.map(|chip| drm_frames(&chip.pictures, from)).transpose()?;
        let line = CString::new(filters(kind, from, part, out)).unwrap();
        // SAFETY: the graph owns the filters made in it; what else is made here is freed here.
        unsafe {
            let graph = Owned::new(ffi::avfilter_graph_alloc(), ffi::avfilter_graph_free, "the filters")?;
            let end = |kind: &CStr, name: &CStr| {
                let filter = ffi::avfilter_graph_alloc_filter(graph.as_ptr(), ffi::avfilter_get_by_name(kind.as_ptr()), name.as_ptr());
                if filter.is_null() { Err(Error::new("the filters", -libc::ENOMEM)) } else { Ok(filter) }
            };
            let (source, sink) = (end(c"buffer", c"in")?, end(c"buffersink", c"out")?);
            let about = ffi::av_buffersrc_parameters_alloc();
            if about.is_null() {
                return Err(Error::new("the filters", -libc::ENOMEM));
            }
            (*about).format = if frames.is_some() { ffi::AVPixelFormat_AV_PIX_FMT_DRM_PRIME } else { ffi::AVPixelFormat_AV_PIX_FMT_BGR0 };
            (*about).width = from.0 as c_int;
            (*about).height = from.1 as c_int;
            (*about).time_base = ffi::AVRational { num: 1, den: TICKS };
            (*about).color_space = ffi::AVColorSpace_AVCOL_SPC_RGB;
            (*about).color_range = ffi::AVColorRange_AVCOL_RANGE_JPEG;
            (*about).hw_frames_ctx = frames.as_ref().map_or(ptr::null_mut(), |frames| frames.as_ptr());
            let set = ffi::av_buffersrc_parameters_set(source, about);
            ffi::av_free(about.cast());
            ok(set, "the filters")?;
            ok(ffi::avfilter_init_str(source, ptr::null()), "the filters")?;
            ok(ffi::avfilter_init_str(sink, ptr::null()), "the filters")?;

            let mut segment = ptr::null_mut();
            ok(ffi::avfilter_graph_segment_parse(graph.as_ptr(), line.as_ptr(), 0, &mut segment), "the filters")?;
            let segment = Owned::new(segment, ffi::avfilter_graph_segment_free, "the filters")?;
            ok(ffi::avfilter_graph_segment_create_filters(segment.as_ptr(), 0), "the filters")?;
            if let Some(chip) = chip {
                // Between made and begun is the only time a filter can be told its chip.
                for filter in std::slice::from_raw_parts(graph.filters, graph.nb_filters as usize) {
                    if *filter != source && *filter != sink {
                        (**filter).hw_device_ctx = ffi::av_buffer_ref(chip.video.as_ptr());
                    }
                }
            }
            let (mut first, mut last) = (ptr::null_mut(), ptr::null_mut());
            let applied = ffi::avfilter_graph_segment_apply(segment.as_ptr(), 0, &mut first, &mut last);
            let linked = if applied >= 0 && !first.is_null() && !last.is_null() {
                ffi::avfilter_link(source, 0, (*first).filter_ctx, (*first).pad_idx as u32)
                    .min(ffi::avfilter_link((*last).filter_ctx, (*last).pad_idx as u32, sink, 0))
            } else {
                if applied < 0 { applied } else { -libc::EINVAL }
            };
            ffi::avfilter_inout_free(&mut first);
            ffi::avfilter_inout_free(&mut last);
            ok(linked, "the filters")?;
            ok(ffi::avfilter_graph_config(graph.as_ptr(), ptr::null_mut()), "the filters")?;
            Ok(Self { from, source, sink, _graph: graph, frames })
        }
    }

    /// The picture as a frame, without copying it.
    fn wrap(&self, picture: &Picture) -> Result<Frame, Error> {
        unsafe extern "C" fn keep(_: *mut std::ffi::c_void, _: *mut u8) {}
        let mut frame = av::frame()?;
        frame.width = picture.size.0 as c_int;
        frame.height = picture.size.1 as c_int;
        frame.colorspace = ffi::AVColorSpace_AVCOL_SPC_RGB;
        frame.color_range = ffi::AVColorRange_AVCOL_RANGE_JPEG;
        frame.color_primaries = ffi::AVColorPrimaries_AVCOL_PRI_BT709;
        frame.color_trc = ffi::AVColorTransferCharacteristic_AVCOL_TRC_BT709;
        let (data, bytes) = match picture.pixels {
            Pixels::Graphics(planes) => {
                frame.format = ffi::AVPixelFormat_AV_PIX_FMT_DRM_PRIME;
                let frames = self.frames.as_ref().ok_or(Error::new("a picture from another place", -libc::EINVAL))?;
                // SAFETY: a counted reference, which the frame gives back.
                frame.hw_frames_ctx = unsafe { ffi::av_buffer_ref(frames.as_ptr()) };
                (planes.cast_mut().cast::<u8>(), size_of::<ffi::AVDRMFrameDescriptor>())
            }
            Pixels::Memory(data, stride) => {
                frame.format = ffi::AVPixelFormat_AV_PIX_FMT_BGR0;
                frame.linesize[0] = stride as c_int;
                (data, stride * picture.size.1 as usize)
            }
        };
        frame.data[0] = data;
        // SAFETY: `keep` frees nothing: the pixels are the caller's, and outlive the frame (`give`).
        frame.buf[0] = unsafe { ffi::av_buffer_create(data, bytes, Some(keep), ptr::null_mut(), ffi::AV_BUFFER_FLAG_READONLY as c_int) };
        Ok(frame)
    }
}

fn drm_frames(device: &Buffer, (w, h): (u32, u32)) -> Result<Buffer, Error> {
    // SAFETY: a frames context's data is an `AVHWFramesContext`.
    unsafe {
        let frames = Owned::new(ffi::av_hwframe_ctx_alloc(device.as_ptr()), ffi::av_buffer_unref, "the pictures' place")?;
        let about = frames.data.cast::<ffi::AVHWFramesContext>();
        (*about).format = ffi::AVPixelFormat_AV_PIX_FMT_DRM_PRIME;
        (*about).sw_format = ffi::AVPixelFormat_AV_PIX_FMT_BGR0;
        (*about).width = w as c_int;
        (*about).height = h as c_int;
        ok(ffi::av_hwframe_ctx_init(frames.as_ptr()), "the pictures' place")?;
        Ok(frames)
    }
}

#[cfg(test)]
#[path = "tests/video.rs"]
mod tests;
