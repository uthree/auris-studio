//! Verified downloads for the Android VOICEVOX library.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};

struct Asset {
    url: &'static str,
    size: u64,
    hash: &'static str,
}
const MODEL: Asset = Asset {
    url: "https://github.com/VOICEVOX/voicevox_vvm/releases/download/0.16.4/s0.vvm",
    size: 130412376,
    hash: "e97971e3d9c0feaf7a373a5b13b905a885731ce61eef489857055a6631030038",
};
// Same release as the official CORE 0.16.4 downloader.
const DICT: Asset = Asset {
    url: "https://github.com/r9y9/open_jtalk/releases/download/v1.11.1/open_jtalk_dic_utf_8-1.11.tar.gz",
    size: 23646843,
    hash: "fe6ba0e43542cef98339abdffd903e062008ea170b04e7e2a35da805902f382a",
};

/// Progress for one user-initiated transfer.
#[derive(Default)]
pub struct Transfer {
    total: AtomicU64,
    received: AtomicU64,
    cancelled: AtomicBool,
}
impl Transfer {
    /// Bytes received and expected.
    pub fn progress(&self) -> (u64, u64) {
        (
            self.received.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }
    /// Stop before publishing a partial download.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    /// Whether cancellation was requested.
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    fn check(&self) -> io::Result<()> {
        if self.cancelled() {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    }
    fn receive(
        &self,
        asset: &Asset,
        mut input: impl Read,
        mut output: impl Write,
    ) -> io::Result<()> {
        let mut hash = Sha256::new();
        let mut remaining = asset.size;
        let mut buf = [0; 32768];
        loop {
            self.check()?;
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            remaining = remaining
                .checked_sub(n as u64)
                .ok_or_else(|| io::Error::other("Download exceeds expected size"))?;
            output.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            self.received.fetch_add(n as u64, Ordering::Relaxed);
        }
        if remaining != 0 || hex::encode(hash.finalize()) != asset.hash {
            return Err(io::Error::other(
                "VOICEVOX download failed SHA-256 verification",
            ));
        }
        self.check()
    }
    fn fetch(&self, asset: &Asset, output: impl Write) -> io::Result<()> {
        self.check()?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(900)))
            .timeout_global(Some(Duration::from_secs(900)))
            .build()
            .into();
        let mut response = agent.get(asset.url).call().map_err(io::Error::other)?;
        self.receive(asset, response.body_mut().as_reader(), output)
    }
    /// Write verified resources to a temporary folder owned by the caller.
    pub fn download(&self, folder: &Path, dictionary: bool, model: bool) -> io::Result<()> {
        self.total.store(
            u64::from(dictionary) * DICT.size + u64::from(model) * MODEL.size,
            Ordering::Relaxed,
        );
        if dictionary {
            let mut archive = Vec::new();
            self.fetch(&DICT, &mut archive)?;
            extract_dictionary(&archive, &folder.join("open_jtalk_dic"))?;
        }
        if model {
            self.fetch(&MODEL, fs::File::create_new(folder.join("s0.vvm"))?)?;
        }
        self.check()
    }
}

// Only the digest-pinned tarball reaches this function. Never use archive names as paths.
fn extract_dictionary(bytes: &[u8], folder: &Path) -> io::Result<()> {
    let mut input = flate2::read::GzDecoder::new(bytes);
    fs::create_dir(folder)?;
    let mut header = [0; 512];
    input.read_exact(&mut header)?;
    for (name, len) in [
        ("matrix.bin", 3792262u64),
        ("right-id.def", 77672),
        ("pos-id.def", 1923),
        ("COPYING", 5865),
        ("rewrite.def", 7457),
        ("left-id.def", 77672),
        ("sys.dic", 103073776),
        ("char.bin", 262496),
        ("unk.dic", 5690),
    ] {
        input.read_exact(&mut header)?;
        if !header.starts_with(format!("open_jtalk_dic_utf_8-1.11/{name}\0").as_bytes()) {
            return Err(io::Error::other("Unexpected dictionary layout"));
        }
        let mut file = fs::File::create_new(folder.join(name))?;
        if io::copy(&mut input.by_ref().take(len), &mut file)? != len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        input.read_exact(&mut header[..((512 - len % 512) % 512) as usize])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_truncation_corruption_overflow_and_cancel() {
        let asset = Asset {
            url: "",
            size: 3,
            hash: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        for input in ["ab", "abd", "abcd"] {
            assert!(
                Transfer::default()
                    .receive(&asset, input.as_bytes(), io::sink())
                    .is_err()
            );
        }
        let tr = Transfer::default();
        tr.receive(&asset, &b"abc"[..], io::sink()).unwrap();
        assert_eq!(tr.progress().0, 3);
        tr.cancel();
        assert!(tr.receive(&asset, &b"abc"[..], io::sink()).is_err());
    }
    #[test]
    #[ignore = "downloads the two pinned public assets"]
    fn official_assets() {
        let folder = tempfile::tempdir().unwrap();
        let tr = Transfer::default();
        tr.download(folder.path(), true, true).unwrap();
        assert_eq!(
            tr.progress(),
            (DICT.size + MODEL.size, DICT.size + MODEL.size)
        );
        assert_eq!(
            fs::metadata(folder.path().join("open_jtalk_dic/sys.dic"))
                .unwrap()
                .len(),
            103073776
        );
    }
}
