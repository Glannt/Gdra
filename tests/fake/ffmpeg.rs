//! Stands in for ffmpeg.exe and ffprobe.exe in window_tests: the same arguments and answers, but no sound is read or made.
use std::{path::Path, time::Duration};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-version") { return println!("ffmpeg version fake"); }
    let file = args.last().and_then(|a| a.strip_prefix("file:")).expect("a file comes last");
    if Path::new(&args[0]).file_stem().is_some_and(|n| n == "ffprobe") {
        // As a source that hangs.
        if file.contains("slow") { std::thread::sleep(Duration::from_secs(60)); }
        let codec = if std::fs::read(file).unwrap().starts_with(b"FAKE mp3") { "mp3" } else { "pcm_s16le" };
        println!("streams.stream.0.index=0\nstreams.stream.0.codec_name=\"{codec}\"\nstreams.stream.0.codec_type=\"audio\"\nformat.format_name=\"wav\"\nformat.duration=\"65.0\"");
    } else {
        let format = args.iter().position(|a| a == "-f").map(|i| args[i + 1].as_str()).expect("a format");
        std::fs::write(file, format!("FAKE {format}")).unwrap();
    }
}
