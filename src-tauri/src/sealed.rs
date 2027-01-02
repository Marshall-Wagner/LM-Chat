// The outside of a backup file: encrypted blocks that are written and read one after the
// other, so that a large backup doesn't have to fit into memory.
//
//   "LMCHATBACKUP1\n", 16 bytes of salt, then for each block:
//   1 if it is the last one or else 0, its length (4 bytes, big-endian), AES-256-GCM ciphertext
//
// The Android app reads and writes the same format, in SealedFile.java.

use crate::crypto::{self, Crypto};
use std::io::{self, Read, Write};

const MAGIC: &[u8; 14] = b"LMCHATBACKUP1\n";
const SALT_LEN: usize = 16;
const TAG_LEN: usize = 16;
const BLOCK_LEN: usize = 64 * 1024;

pub const NOT_A_BACKUP: &str = "This is not a backup of LM Chat, or it comes from a newer version.";
pub const WRONG_CODE: &str = "This code doesn't fit the backup.";
pub const DAMAGED: &str = "This backup is damaged or incomplete.";

pub struct Sealer<W: Write> {
    out: W,
    key: Crypto,
    block: Vec<u8>,
    number: u64,
}

impl<W: Write> Sealer<W> {
    pub fn new(mut out: W, code: &str) -> io::Result<Self> {
        let salt = crypto::new_salt();
        out.write_all(MAGIC)?;
        out.write_all(&salt)?;
        Ok(Self { out, key: crypto::backup_key(code, &salt), block: Vec::with_capacity(BLOCK_LEN), number: 0 })
    }

    fn write_block(&mut self, last: bool) -> io::Result<()> {
        let sealed = self.key.seal(self.number, last, &self.block).map_err(io::Error::other)?;
        self.out.write_all(&[last.into()])?;
        self.out.write_all(&(sealed.len() as u32).to_be_bytes())?;
        self.out.write_all(&sealed)?;
        self.number += 1;
        self.block.clear();
        Ok(())
    }

    /// Without this, the file counts as incomplete.
    pub fn finish(mut self) -> io::Result<W> {
        self.write_block(true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.block.len() == BLOCK_LEN {
            self.write_block(false)?;
        }
        let fits = bytes.len().min(BLOCK_LEN - self.block.len());
        self.block.extend_from_slice(&bytes[..fits]);
        Ok(fits)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Whether a file starts like a backup.
pub fn is_backup(mut input: impl Read) -> bool {
    let mut start = [0u8; MAGIC.len()];
    input.read_exact(&mut start).is_ok() && start == *MAGIC
}

/// Its errors are meant for the user.
pub struct Unsealer<R: Read> {
    input: R,
    key: Crypto,
    block: Vec<u8>,
    at: usize,
    number: u64,
    is_last: bool,
}

impl<R: Read> Unsealer<R> {
    pub fn new(mut input: R, code: &str) -> io::Result<Self> {
        let mut start = [0u8; MAGIC.len() + SALT_LEN];
        input.read_exact(&mut start).map_err(|e| if is_cut(&e) { io::Error::other(NOT_A_BACKUP) } else { e })?;
        let (magic, salt) = start.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(io::Error::other(NOT_A_BACKUP));
        }
        Ok(Self { input, key: crypto::backup_key(code, salt), block: Vec::new(), at: 0, number: 0, is_last: false })
    }

    fn read_block(&mut self) -> io::Result<()> {
        let damaged = |e: io::Error| if is_cut(&e) { io::Error::other(DAMAGED) } else { e };
        let mut head = [0u8; 5];
        self.input.read_exact(&mut head).map_err(damaged)?;
        let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if head[0] > 1 || !(TAG_LEN..=BLOCK_LEN + TAG_LEN).contains(&length) {
            return Err(io::Error::other(DAMAGED));
        }
        let mut sealed = vec![0u8; length];
        self.input.read_exact(&mut sealed).map_err(damaged)?;
        self.is_last = head[0] == 1;
        self.block = self
            .key
            .unseal(self.number, self.is_last, &sealed)
            .ok_or_else(|| io::Error::other(if self.number == 0 { WRONG_CODE } else { DAMAGED }))?;
        self.at = 0;
        self.number += 1;
        // Nothing may follow.
        if self.is_last && self.input.read(&mut [0u8])? != 0 {
            return Err(io::Error::other(DAMAGED));
        }
        Ok(())
    }
}

impl<R: Read> Read for Unsealer<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.at == self.block.len() {
            if self.is_last {
                return Ok(0);
            }
            self.read_block()?;
        }
        let count = buffer.len().min(self.block.len() - self.at);
        buffer[..count].copy_from_slice(&self.block[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

fn is_cut(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::UnexpectedEof
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "012345678901234567890123456789";

    fn seal(data: &[u8]) -> Vec<u8> {
        let mut out = Sealer::new(Vec::new(), CODE).unwrap();
        out.write_all(data).unwrap();
        out.finish().unwrap()
    }

    fn unseal(file: &[u8], code: &str) -> Result<Vec<u8>, String> {
        let mut data = Vec::new();
        Unsealer::new(file, code).and_then(|mut r| r.read_to_end(&mut data)).map_err(|e| e.to_string())?;
        Ok(data)
    }

    #[test]
    fn what_goes_in_comes_out() {
        for length in [0, 1, BLOCK_LEN - 1, BLOCK_LEN, BLOCK_LEN + 1, 3 * BLOCK_LEN + 5] {
            let data: Vec<u8> = (0..length).map(|i| (i % 251) as u8).collect();
            assert_eq!(unseal(&seal(&data), CODE).as_deref(), Ok(&data[..]), "{length}");
        }
        assert_ne!(seal(b"same"), seal(b"same"), "every file has its own key");
    }

    #[test]
    fn notices_every_kind_of_damage() {
        let data = vec![7u8; 2 * BLOCK_LEN + 100];
        let file = seal(&data);
        let start = MAGIC.len() + SALT_LEN;
        let block = 5 + BLOCK_LEN + TAG_LEN;
        assert_eq!(unseal(&file, "012345678901234567890123456780"), Err(WRONG_CODE.into()));
        for other in [&b""[..], b"short", &[b'x'; 200]] {
            assert_eq!(unseal(other, CODE), Err(NOT_A_BACKUP.into()));
        }
        // Cut off in the middle of a block, and right after one
        for length in [start + 3, start + block - 1, start + block, start + 2 * block, file.len() - 1] {
            assert_eq!(unseal(&file[..length], CODE), Err(DAMAGED.into()), "{length}");
        }
        let mut more = file.clone();
        more.push(0);
        assert_eq!(unseal(&more, CODE), Err(DAMAGED.into()));
        let mut changed = file.clone();
        changed[start + block + 50] ^= 1;
        assert_eq!(unseal(&changed, CODE), Err(DAMAGED.into()));
        // The first two blocks in the other order
        let swapped = [&file[..start], &file[start + block..start + 2 * block], &file[start..start + block], &file[start + 2 * block..]].concat();
        assert!(unseal(&swapped, CODE).is_err());
        // A block in the middle that claims to be the last one
        let mut shorter = file[..start + 2 * block].to_vec();
        shorter[start + block] = 1;
        assert_eq!(unseal(&shorter, CODE), Err(DAMAGED.into()));
    }
}
