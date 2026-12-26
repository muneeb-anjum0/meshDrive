//! Coordinator-only MDCH v1 encoding. No key material crosses the transport trait.
use crate::CoordinatorError as Error;
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use meshdrive_core::{ChunkGenerationId, ChunkId, PlaintextDigest, hash_plaintext_chunk};
use std::{fs::File, io::Write, path::Path};
use zeroize::Zeroizing;

const PREFIX: &[u8; 8] = b"MDCH\x01\0\x01\0";
const OVERHEAD: usize = 52;

fn key_error() -> Error {
    Error::InvalidInput("missing or invalid private encryption key".into())
}
fn authentication() -> Error {
    Error::IntegrityFailure("encrypted payload authentication failed".into())
}
fn random(data: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(data)
        .map_err(|_| Error::Internal("operating system randomness unavailable".into()))
}

/// Provision a new binary key without replacing any existing directory entry.
pub fn provision(path: &Path) -> Result<(), Error> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut key = Zeroizing::new([0u8; 32]);
    random(key.as_mut())?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| key_error())?;
    temp.write_all(key.as_ref())
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| key_error())?;
    temp.persist_noclobber(path).map_err(|_| {
        Error::InvalidInput("cannot install encryption key without overwrite".into())
    })?;
    File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(|_| key_error())
}

pub(crate) struct Cipher {
    aead: XChaCha20Poly1305,
    pub id: String,
    max: usize,
}
impl std::fmt::Debug for Cipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cipher([REDACTED])")
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Context {
    pub chunk: ChunkId,
    pub generation: ChunkGenerationId,
    pub digest: PlaintextDigest,
    pub len: u64,
}
impl Context {
    fn aad(self, max: usize) -> Result<[u8; 76], Error> {
        let len = u32::try_from(self.len).map_err(|_| authentication())?;
        if len == 0 || len as usize > max {
            return Err(authentication());
        }
        let mut a = [0; 76];
        a[..8].copy_from_slice(PREFIX);
        a[8..24].copy_from_slice(self.chunk.as_bytes());
        a[24..40].copy_from_slice(self.generation.as_bytes());
        a[40..72].copy_from_slice(self.digest.as_bytes());
        a[72..].copy_from_slice(&len.to_le_bytes());
        Ok(a)
    }
}
impl Cipher {
    pub fn load(path: &Path, max: u64) -> Result<Self, Error> {
        let raw = meshdrive_protocol::tls::private_file(path, 32).map_err(|_| key_error())?;
        if raw.len() != 32 || raw.iter().all(|x| *x == raw[0]) {
            return Err(key_error());
        }
        Self::new(&raw, max)
    }
    fn new(raw: &[u8], max: u64) -> Result<Self, Error> {
        let aead = XChaCha20Poly1305::new_from_slice(raw).map_err(|_| key_error())?;
        let id = blake3::hash(raw).to_hex().to_string();
        Ok(Self {
            aead,
            id,
            max: usize::try_from(max).map_err(|_| key_error())?,
        })
    }
    pub fn seal(&self, c: Context, data: &[u8]) -> Result<Vec<u8>, Error> {
        let aad = c.aad(self.max)?;
        if data.len() as u64 != c.len || hash_plaintext_chunk(data) != c.digest {
            return Err(authentication());
        }
        let mut nonce = [0u8; 24];
        random(&mut nonce)?;
        let mut out = Vec::with_capacity(
            data.len()
                .checked_add(OVERHEAD)
                .ok_or_else(authentication)?,
        );
        out.extend_from_slice(PREFIX);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&aad[72..]);
        out.extend(
            self.aead
                .encrypt(
                    &XNonce::from(nonce),
                    Payload {
                        msg: data,
                        aad: &aad,
                    },
                )
                .map_err(|_| authentication())?,
        );
        Ok(out)
    }
    pub fn open(&self, c: Context, raw: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let aad = c.aad(self.max)?;
        if raw.len().checked_sub(OVERHEAD) != Some(c.len as usize)
            || raw.get(..8) != Some(PREFIX)
            || raw.get(32..36) != Some(&aad[72..])
        {
            return Err(authentication());
        }
        let nonce = XNonce::try_from(&raw[8..32]).map_err(|_| authentication())?;
        let plain = Zeroizing::new(
            self.aead
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &raw[36..],
                        aad: &aad,
                    },
                )
                .map_err(|_| authentication())?,
        );
        if hash_plaintext_chunk(&plain) != c.digest {
            return Err(authentication());
        }
        Ok(plain)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    fn context(data: &[u8]) -> Context {
        Context {
            chunk: ChunkId::new(),
            generation: ChunkGenerationId::new(),
            len: data.len() as u64,
            digest: hash_plaintext_chunk(data),
        }
    }
    #[test]
    fn ietf_xchacha_appendix_a1() {
        // draft-irtf-cfrg-xchacha, Appendix A.1, via RustCrypto 0.11 test data.
        let key = [
            0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0x8c, 0x8d,
            0x8e, 0x8f, 0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0x9b,
            0x9c, 0x9d, 0x9e, 0x9f,
        ];
        let aad = [
            0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
        ];
        let nonce = [
            0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d,
            0x4e, 0x4f, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57,
        ];
        let ciphertext = [
            0xbd, 0x6d, 0x17, 0x9d, 0x3e, 0x83, 0xd4, 0x3b, 0x95, 0x76, 0x57, 0x94, 0x93, 0xc0,
            0xe9, 0x39, 0x57, 0x2a, 0x17, 0x00, 0x25, 0x2b, 0xfa, 0xcc, 0xbe, 0xd2, 0x90, 0x2c,
            0x21, 0x39, 0x6c, 0xbb, 0x73, 0x1c, 0x7f, 0x1b, 0x0b, 0x4a, 0xa6, 0x44, 0x0b, 0xf3,
            0xa8, 0x2f, 0x4e, 0xda, 0x7e, 0x39, 0xae, 0x64, 0xc6, 0x70, 0x8c, 0x54, 0xc2, 0x16,
            0xcb, 0x96, 0xb7, 0x2e, 0x12, 0x13, 0xb4, 0x52, 0x2f, 0x8c, 0x9b, 0xa4, 0x0d, 0xb5,
            0xd9, 0x45, 0xb1, 0x1b, 0x69, 0xb9, 0x82, 0xc1, 0xbb, 0x9e, 0x3f, 0x3f, 0xac, 0x2b,
            0xc3, 0x69, 0x48, 0x8f, 0x76, 0xb2, 0x38, 0x35, 0x65, 0xd3, 0xff, 0xf9, 0x21, 0xf9,
            0x66, 0x4c, 0x97, 0x63, 0x7d, 0xa9, 0x76, 0x88, 0x12, 0xf6, 0x15, 0xc6, 0x8b, 0x13,
            0xb5, 0x2e,
        ];
        let tag = [
            0xc0, 0x87, 0x59, 0x24, 0xc1, 0xc7, 0x98, 0x79, 0x47, 0xde, 0xaf, 0xd8, 0x78, 0x0a,
            0xcf, 0x49,
        ];
        let data=b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let cipher = XChaCha20Poly1305::new_from_slice(&key).unwrap();
        assert_eq!(
            cipher
                .encrypt(
                    &nonce.into(),
                    Payload {
                        msg: data,
                        aad: &aad
                    }
                )
                .unwrap(),
            [ciphertext.as_slice(), tag.as_slice()].concat()
        );
    }
    #[test]
    fn authenticated_context_and_all_envelope_bytes() {
        let cipher = Cipher::new(&[1; 32], 1024).unwrap();
        let data = b"nonempty";
        let c = context(data);
        let raw = cipher.seal(c, data).unwrap();
        assert_eq!(raw.len(), data.len() + 52);
        assert_eq!(cipher.open(c, &raw).unwrap().as_slice(), data);
        assert_ne!(&raw[8..32], &cipher.seal(c, data).unwrap()[8..32]);
        for i in 0..raw.len() {
            let mut altered = raw.clone();
            altered[i] ^= 1;
            assert!(cipher.open(c, &altered).is_err());
            assert!(cipher.open(c, &raw[..i]).is_err());
        }
        for wrong in [
            Context {
                chunk: ChunkId::new(),
                ..c
            },
            Context {
                generation: ChunkGenerationId::new(),
                ..c
            },
            Context {
                digest: hash_plaintext_chunk(b"other"),
                ..c
            },
            Context { len: 1, ..c },
            Context { len: u64::MAX, ..c },
        ] {
            assert!(cipher.open(wrong, &raw).is_err());
        }
        assert!(Cipher::new(&[2; 32], 1024).unwrap().open(c, &raw).is_err());
        let mut extra = raw;
        extra.push(0);
        assert!(cipher.open(c, &extra).is_err());
        assert!(cipher.seal(context(&[]), &[]).is_err());
        assert!(cipher.seal(c, b"different").is_err());
    }
    #[test]
    fn random_binary_and_configured_limit() {
        let cap = 4194304;
        let cipher = Cipher::new(&[3; 32], cap).unwrap();
        for len in [1, cap as usize] {
            let mut input = vec![0; len];
            random(&mut input).unwrap();
            let c = context(&input);
            let raw = cipher.seal(c, &input).unwrap();
            assert_eq!(cipher.open(c, &raw).unwrap().as_slice(), input);
            assert!(
                Cipher::new(&[3; 32], len as u64 - 1)
                    .unwrap()
                    .open(c, &raw)
                    .is_err()
            );
        }
    }
    proptest::proptest! {
     #[test]
     fn arbitrary_bytes_do_not_parse(raw in proptest::collection::vec(proptest::num::u8::ANY,0..2048)){
     let cipher=Cipher::new(&[4;32],1024).unwrap();
     let c=context(b"secret");
     proptest::prop_assert!(cipher.open(c,&raw).is_err());
     }
    }
    #[test]
    fn key_management() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("master.key");
        let load = || Cipher::load(&path, 4096);
        assert!(load().is_err());
        provision(&path).unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let first = load().unwrap();
        assert_eq!(format!("{first:?}"), "Cipher([REDACTED])");
        assert!(provision(&path).is_err());
        assert_eq!(first.id, load().unwrap().id);
        let alias = dir.path().join("alias");
        symlink(&path, &alias).unwrap();
        assert!(Cipher::load(&alias, 4096).is_err());
        assert!(provision(&alias).is_err());
        assert!(Cipher::load(dir.path(), 4096).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load().is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        for n in [0, 1, 31, 32, 33, 65536] {
            std::fs::write(&path, vec![0; n]).unwrap();
            assert!(load().is_err());
        }
    }
}
