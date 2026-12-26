//! Reading bytes that may be damaged, and writing them.
use crate::Result;

pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.bytes.len());
        let end = end.ok_or_else(|| format!("the data ends too early, at byte {}", self.at))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }
    pub fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn u64(&mut self) -> Result<u64> {
        Ok(self.u32()? as u64 | (self.u32()? as u64) << 32)
    }
    /// A count of things that take at least `each` bytes here, so a lie can't make us reserve much memory.
    pub fn count(&mut self, each: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        if n.checked_mul(each).map_or(true, |bytes| bytes > self.bytes.len() - self.at) {
            return Err(format!("the data claims {n} items at byte {}, which can't be", self.at));
        }
        Ok(n)
    }
    pub fn text(&mut self) -> Result<String> {
        let n = self.count(1)?;
        let bytes = self.take(n)?.to_vec();
        String::from_utf8(bytes).map_err(|_| format!("a text before byte {} isn't UTF-8", self.at))
    }
    pub fn words(&mut self, count: usize) -> Result<Vec<u32>> {
        let bytes = self.take(count.checked_mul(4).ok_or("too many words")?)?;
        Ok(bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
    }
    /// What wasn't read yet.
    pub fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or(&[])
    }

    pub fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

pub fn put_text(out: &mut Vec<u8>, text: &str) {
    put(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

pub fn put(out: &mut Vec<u8>, word: u32) {
    out.extend_from_slice(&word.to_le_bytes());
}

pub fn put_words(out: &mut Vec<u8>, words: &[u32]) {
    #[cfg(target_endian = "little")]
    {
        // Each u32 has four initialized bytes without padding, already in the wire order.
        let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) };
        out.extend_from_slice(bytes);
    }
    #[cfg(target_endian = "big")]
    for word in words {
        put(out, *word);
    }
}
