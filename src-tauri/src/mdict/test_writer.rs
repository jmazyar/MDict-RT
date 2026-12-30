//! Minimal MDict writer used to produce fixtures for the tests (`crate::mdict::test_writer`).

use super::*;
use std::io::Write;

pub struct Options {
    pub v2: bool,
    pub utf16: bool,
    pub encrypt_index: bool,
    pub compression: u8,
    pub title: &'static str,
}

fn number(out: &mut Vec<u8>, value: u64, v2: bool) {
    if v2 {
        out.extend_from_slice(&value.to_be_bytes());
    } else {
        out.extend_from_slice(&(value as u32).to_be_bytes());
    }
}

fn text(value: &str, utf16: bool) -> Vec<u8> {
    if utf16 {
        value.encode_utf16().flat_map(u16::to_le_bytes).collect()
    } else {
        value.as_bytes().to_vec()
    }
}

fn compress(data: &[u8], compression: u8) -> Vec<u8> {
    let mut out = vec![compression, 0, 0, 0, 0, 0, 0, 0];
    match compression {
        0 => out.extend_from_slice(data),
        2 => {
            let mut encoder =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(data).unwrap();
            out.extend(encoder.finish().unwrap());
        }
        _ => unimplemented!(),
    }
    out
}

/// Writes entries (already sorted) using two key blocks and two record
/// blocks, with the record split in the middle of an entry.
pub fn build(entries: &[(&str, &[u8])], o: &Options) -> Vec<u8> {
    let v2 = o.v2;
    let encoding = if o.utf16 { "UTF-16" } else { "UTF-8" };
    let header = format!(
        "<Dictionary GeneratedByEngineVersion=\"{}\" Encrypted=\"{}\" Encoding=\"{encoding}\" Title=\"{}\"/>\r\n\0",
        if v2 { "2.0" } else { "1.2" },
        if o.encrypt_index { 2 } else { 0 },
        o.title
    );
    let header = text(&header, true);
    let mut out = Vec::new();
    out.extend_from_slice(&(header.len() as u32).to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&[0; 4]);

    let mut records = Vec::new();
    let mut offsets = Vec::new();
    for (_, record) in entries {
        offsets.push(records.len() as u64);
        records.extend_from_slice(record);
    }

    let terminator: &[u8] = if o.utf16 { &[0, 0] } else { &[0] };
    let middle = entries.len() / 2;
    let mut key_info = Vec::new();
    let mut key_blocks = Vec::new();
    for range in [0..middle, middle..entries.len()] {
        let mut block = Vec::new();
        for i in range.clone() {
            number(&mut block, offsets[i], v2);
            block.extend(text(entries[i].0, o.utf16));
            block.extend_from_slice(terminator);
        }
        let compressed = compress(&block, o.compression);
        number(&mut key_info, range.len() as u64, v2);
        for word in [entries[range.start].0, entries[range.end - 1].0] {
            let len = word.chars().map(char::len_utf16).sum::<usize>();
            let len = if o.utf16 { len } else { word.len() };
            if v2 {
                key_info.extend_from_slice(&(len as u16).to_be_bytes());
                key_info.extend(text(word, o.utf16));
                key_info.extend_from_slice(terminator);
            } else {
                key_info.push(len as u8);
                key_info.extend(text(word, o.utf16));
            }
        }
        number(&mut key_info, compressed.len() as u64, v2);
        number(&mut key_info, block.len() as u64, v2);
        key_blocks.extend(compressed);
    }
    let key_info_len = key_info.len() as u64;
    if v2 {
        key_info = compress(&key_info, 2);
        key_info[4..8].copy_from_slice(&[1, 2, 3, 4]);
        if o.encrypt_index {
            key_info = encrypt_key_info(&key_info);
        }
    }

    number(&mut out, 2, v2);
    number(&mut out, entries.len() as u64, v2);
    if v2 {
        number(&mut out, key_info_len, v2);
    }
    number(&mut out, key_info.len() as u64, v2);
    number(&mut out, key_blocks.len() as u64, v2);
    if v2 {
        out.extend_from_slice(&[0; 4]);
    }
    out.extend(key_info);
    out.extend(key_blocks);

    let split = (offsets[middle] as usize + 1).min(records.len());
    let parts = [&records[..split], &records[split..]];
    let compressed: Vec<Vec<u8>> = parts.iter().map(|p| compress(p, o.compression)).collect();
    number(&mut out, 2, v2);
    number(&mut out, entries.len() as u64, v2);
    number(&mut out, if v2 { 32 } else { 16 }, v2);
    number(&mut out, compressed.iter().map(|c| c.len() as u64).sum(), v2);
    for (part, block) in parts.iter().zip(&compressed) {
        number(&mut out, block.len() as u64, v2);
        number(&mut out, part.len() as u64, v2);
    }
    for block in compressed {
        out.extend(block);
    }
    out
}
