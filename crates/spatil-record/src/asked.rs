//! The command line.

use std::ffi::OsString;
use std::path::PathBuf;
use std::str::FromStr;

use crate::screen::Target;
use crate::sound::Source;
use crate::video::Rect;

pub const HELP: &str = "\
Usage: spatil-record --file FILE.mp4 [options]
       spatil-record --list

  --screen NAME         a screen (the first, if nothing is named)
  --window ID           a window, by the id --list gives
  --area X,Y,WxH        only this part of it, in pixels
  --sound WHAT          computer, microphone, or both: computer,microphone
  --cursor              with the pointer in the picture
  --fps N               pictures a second, at most (60)
  --fps-processor N     the same, when the processor makes the video (30)
  --quality N           16 is the sharpest and largest, 34 the smallest (24)
  --encoder WHAT        any, or processor

Ctrl+C stops it and finishes the file. What it does is said on stdout, a line of JSON each.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Any,
    Processor,
}

#[derive(Debug)]
pub struct Asked {
    pub list: bool,
    pub target: Target,
    pub part: Option<Rect>,
    pub file: PathBuf,
    pub sounds: Vec<Source>,
    pub cursor: bool,
    pub fps: u32,
    pub fps_processor: u32,
    pub quality: u8,
    pub encoding: Encoding,
}

pub fn read(mut args: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let mut asked = Asked {
        list: false,
        target: Target::Screen(None),
        part: None,
        file: PathBuf::new(),
        sounds: vec![],
        cursor: false,
        fps: 60,
        fps_processor: 30,
        quality: 24,
        encoding: Encoding::Any,
    };
    while let Some(arg) = args.next() {
        let arg = arg.into_string().map_err(|arg| format!("{} isn't an option", arg.display()))?;
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        let mut word = || value()?.into_string().map_err(|_| format!("{arg} isn't readable"));
        match arg.as_str() {
            "--list" => asked.list = true,
            "--cursor" => asked.cursor = true,
            "--file" => asked.file = value()?.into(),
            "--screen" => asked.target = Target::Screen(Some(word()?)),
            "--window" => asked.target = Target::Window(word()?),
            "--area" => asked.part = Some(area(&word()?).ok_or("--area is X,Y,WxH in pixels, at least 16x16")?),
            "--fps" => asked.fps = between(&arg, &word()?, 5, 240)?,
            "--fps-processor" => asked.fps_processor = between(&arg, &word()?, 5, 240)?,
            "--quality" => asked.quality = between(&arg, &word()?, 10, 40)?,
            "--encoder" => {
                asked.encoding = match word()?.as_str() {
                    "any" => Encoding::Any,
                    "processor" => Encoding::Processor,
                    other => return Err(format!("{other} isn't an encoder")),
                }
            }
            "--sound" => {
                for name in word()?.split(',') {
                    let source = match name {
                        "computer" => Source::Computer,
                        "microphone" => Source::Microphone,
                        other => return Err(format!("{other} isn't a sound")),
                    };
                    if !asked.sounds.contains(&source) {
                        asked.sounds.push(source);
                    }
                }
            }
            other => return Err(format!("{other} isn't an option")),
        }
    }
    if !asked.list && asked.file.as_os_str().is_empty() {
        return Err("--file is missing".into());
    }
    Ok(asked)
}

fn between<T: FromStr + PartialOrd + std::fmt::Display>(arg: &str, text: &str, least: T, most: T) -> Result<T, String> {
    let number = text.parse().ok().filter(|n| *n >= least && *n <= most);
    number.ok_or_else(|| format!("{arg} is from {least} to {most}"))
}

fn area(text: &str) -> Option<Rect> {
    let mut parts = text.splitn(3, ',');
    let (x, y) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let (w, h) = parts.next()?.split_once('x')?;
    let (w, h) = (w.parse().ok()?, h.parse().ok()?);
    (w >= 16 && h >= 16).then_some(Rect { x, y, w, h })
}

#[cfg(test)]
#[path = "tests/asked.rs"]
mod tests;
