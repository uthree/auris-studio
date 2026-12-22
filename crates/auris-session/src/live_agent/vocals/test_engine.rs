//! Loopback VOICEVOX protocol fixture shared by session and mobile tests.
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

fn request(listener: &TcpListener) -> (TcpStream, String, serde_json::Value) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let mut stream = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "singing request did not arrive");
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("{e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 4096];
        let end = loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(at) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let header = String::from_utf8_lossy(&bytes[..end]);
        let mut parts = header.split_whitespace();
        let method = parts.next().unwrap_or_default();
        let path = parts.next().unwrap().to_string();
        // Voice loading may probe `/version` or `/singers` before synthesis; decline those
        // gracefully so the fixture still serves the subsequent synthesis POSTs.
        if method.eq_ignore_ascii_case("GET") {
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            continue;
        }
        let length: usize = header
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().unwrap())
            })
            .unwrap();
        while bytes.len() < end + length {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
        }
        let body = serde_json::from_slice(&bytes[end..end + length]).unwrap();
        return (stream, path, body);
    }
}

fn reply(mut stream: TcpStream, kind: &str, body: &[u8]) {
    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
    stream.write_all(body).unwrap();
}

pub(crate) fn engine() -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (stream, query_path, score) = request(&listener);
        let count: usize = score["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["frame_length"].as_u64().unwrap() as usize)
            .sum();
        reply(stream,"application/json",serde_json::json!({"f0":vec![261.6256;count],"volume":vec![0.8;count],"phonemes":[{"phoneme":"a","frame_length":count}]}).to_string().as_bytes());
        let (stream, synth_path, query) = request(&listener);
        let frames = query["f0"].as_array().unwrap().len();
        let mut wav = std::io::Cursor::new(Vec::new());
        let mut writer = hound::WavWriter::new(
            &mut wav,
            hound::WavSpec {
                channels: 1,
                sample_rate: 24000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..frames * 256 {
            writer
                .write_sample(
                    ((i as f64 * std::f64::consts::TAU * 261.6256 / 24000.0).sin() * 8000.0) as i16,
                )
                .unwrap();
        }
        writer.finalize().unwrap();
        reply(stream, "audio/wav", &wav.into_inner());
        vec![query_path, synth_path]
    });
    (url, worker)
}
