use js_sys::Uint8Array;
use std::io::{self, Read, Seek, SeekFrom};
use web_sys::{Blob, FileReaderSync};

// FileReaderSync is available in a Web Worker. Blob slices let the reader
// index archives and decompress records without copying the entire file.
#[derive(Clone)]
pub struct BrowserFile {
    blob: Blob,
    reader: FileReaderSync,
    position: u64,
}

impl BrowserFile {
    pub fn new(blob: Blob) -> Result<Self, String> {
        let reader = FileReaderSync::new().map_err(|_| "Could not open the browser file reader")?;
        Ok(Self { blob, reader, position: 0 })
    }

    pub fn len(&self) -> u64 {
        self.blob.size() as u64
    }
}

impl Read for BrowserFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let size = (buffer.len() as u64).min(self.len().saturating_sub(self.position)) as usize;
        if size == 0 {
            return Ok(0);
        }
        let failed = |_| io::Error::other("Could not read the selected file");
        let slice = self.blob.slice_with_f64_and_f64(self.position as f64, (self.position + size as u64) as f64)
            .map_err(failed)?;
        let bytes = self.reader.read_as_array_buffer(&slice).map_err(failed)?;
        let data = Uint8Array::new(&bytes);
        if data.length() as usize != size {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "Incomplete browser file slice"));
        }
        data.copy_to(&mut buffer[..size]);
        self.position += size as u64;
        Ok(size)
    }
}

impl Seek for BrowserFile {
    fn seek(&mut self, offset: SeekFrom) -> io::Result<u64> {
        let position = match offset {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
            SeekFrom::End(offset) => self.len().checked_add_signed(offset),
        };
        self.position = position.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid file offset"))?;
        Ok(self.position)
    }
}
