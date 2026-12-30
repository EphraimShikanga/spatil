//! Makes the Rust side of the installed ffmpeg's libraries, whichever version that is.

use std::path::PathBuf;

/// The first libavformat that writes hybrid fragmented mp4 files (ffmpeg 7.1).
const LIBRARIES: [(&str, &str); 5] =
    [("libavformat", "61.7"), ("libavcodec", "61"), ("libavfilter", "10"), ("libavutil", "59"), ("libswresample", "5")];

fn main() {
    println!("cargo:rerun-if-changed=ffmpeg.h");
    let mut bindings = bindgen::Builder::default()
        .header("ffmpeg.h")
        .allowlist_function("(av|avcodec|avformat|avio|avfilter|swr)_.*")
        .allowlist_type("AV(DRM|HW|Codec|Format|Filter|Frame|Packet|Buffer).*")
        .allowlist_var("(AV|AVFMT|AVIO)_.*")
        .layout_tests(false)
        .generate_comments(false);
    for (name, version) in LIBRARIES {
        let library = pkg_config::Config::new().atleast_version(version).probe(name).unwrap_or_else(|err| panic!("{err}"));
        bindings = bindings.clang_args(library.include_paths.iter().map(|path| format!("-I{}", path.display())));
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("ffmpeg.rs");
    bindings.generate().expect("ffmpeg's headers").write_to_file(out).unwrap();
}
