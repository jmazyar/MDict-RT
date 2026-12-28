//! MDict 3.x tagged sections. The key and record data sections describe their
//! own blocks, so lookup does not need to load the redundant index sections.

use super::{
    add_key_data, decompress_payload, read_array, read_vec, split_keys, ArchiveIndex, RecordBlock,
    Res, MAX_RECORD_SIZE,
};
use encoding_rs::UTF_8;
use ripemd::{Digest, Ripemd128};
use std::{
    io::{Read, Seek, SeekFrom},
    ops::Range,
};
use xxhash_rust::xxh64::xxh64;

const RECORD_DATA: u32 = 0x0100_0000;
const KEY_DATA: u32 = 0x0300_0000;

pub(super) struct BlockDecoder {
    uuid_key: Option<[u8; 16]>,
}

impl BlockDecoder {
    pub(super) fn new(uuid: Option<&str>) -> Self {
        let uuid_key = uuid.filter(|value| !value.is_empty()).map(|value| {
            let bytes = value.as_bytes();
            let (left, right) = bytes.split_at(bytes.len().div_ceil(2));
            let mut key = [0; 16];
            key[..8].copy_from_slice(&xxh64(left, 0).to_be_bytes());
            key[8..].copy_from_slice(&xxh64(right, 0).to_be_bytes());
            key
        });
        Self { uuid_key }
    }

    pub(super) fn decode(&self, block: &[u8], expected: usize) -> Res<Vec<u8>> {
        let header = block.get(..8).ok_or("truncated MDict 3.0 block header")?;
        let codec = header[0] & 0x0f;
        let encryption = header[0] >> 4;
        // Copied only when it must be decrypted.
        let mut data = std::borrow::Cow::Borrowed(&block[8..]);
        if encryption != 0 {
            let key = self.uuid_key.unwrap_or_else(|| Ripemd128::digest(&header[4..8]).into());
            let data = data.to_mut();
            let prefix = usize::from(header[1]).min(data.len());
            match encryption {
                1 => xor_prefix(&mut data[..prefix], &key),
                2 => salsa8_prefix(&mut data[..prefix], &key),
                _ => return Err(format!("unsupported MDict 3.0 block encryption method {encryption}")),
            }
        }
        let checksum = u32::from_be_bytes(header[4..8].try_into().unwrap());
        if adler2::adler32_slice(&data) != checksum {
            return Err("MDict 3.0 block checksum mismatch (damaged data or registration key required)".into());
        }

        let decoded = if codec == 2 {
            let mut decoded = Vec::new();
            flate2::read::ZlibDecoder::new(&data[..])
                .take(expected as u64 + 1)
                .read_to_end(&mut decoded)
                .map_err(|error| format!("MDict 3.0 zlib decompression failed: {error}"))?;
            decoded
        } else {
            decompress_payload(codec, &data, expected)?
        };
        if decoded.len() != expected {
            return Err("MDict 3.0 block size does not match its header".into());
        }
        Ok(decoded)
    }
}

pub(super) fn read_index(
    reader: &mut (impl Read + Seek),
    file_len: u64,
    decoder: &BlockDecoder,
) -> Res<ArchiveIndex> {
    let mut key_section = None;
    let mut record_section = None;
    let mut pos = position(reader)?;
    while pos < file_len {
        if file_len - pos < 12 {
            return Err("truncated MDict 3.0 section header".into());
        }
        let kind = u32::from_be_bytes(read_array(reader)?);
        let length = u64::from_be_bytes(read_array(reader)?);
        let start = pos + 12;
        let end = start.checked_add(length).filter(|end| *end <= file_len)
            .ok_or("MDict 3.0 section extends beyond the file")?;
        let slot = match kind {
            KEY_DATA => Some(&mut key_section),
            RECORD_DATA => Some(&mut record_section),
            _ => None,
        };
        if let Some(slot) = slot {
            if slot.replace(start..end).is_some() {
                return Err(format!("duplicated MDict 3.0 section {kind:#010x}"));
            }
        }
        seek(reader, end)?;
        pos = end;
    }

    let key_section = key_section.ok_or("missing MDict 3.0 key data")?;
    let record_section = record_section.ok_or("missing MDict 3.0 record data")?;
    let mut keys = Vec::new();
    let mut key_block_info = Vec::new();
    let mut key_total = 0;
    visit_blocks(reader, key_section, |reader, block| {
        add_key_data(&mut key_total, block.decompressed_size)?;
        let raw = read_vec(reader, block.compressed_size, block.compressed_size)?;
        let data = decoder.decode(&raw, block.decompressed_size as usize)?;
        split_keys(&data, 8, false, UTF_8, &mut keys)?;
        key_block_info.push((raw[0] & 0x0f, block.decompressed_size));
        Ok(())
    })?;
    let mut blocks = Vec::new();
    let total_size = visit_blocks(reader, record_section, |_, block| {
        blocks.push(block);
        Ok(())
    })?;
    if keys.iter().any(|key| key.offset > total_size) {
        return Err("MDict 3.0 key points outside the record data".into());
    }
    Ok(ArchiveIndex { keys, blocks, key_block_info, total_size })
}

fn visit_blocks<R: Read + Seek>(
    reader: &mut R,
    section: Range<u64>,
    mut visit: impl FnMut(&mut R, RecordBlock) -> Res<()>,
) -> Res<u64> {
    if section.end - section.start < 12 {
        return Err("truncated MDict 3.0 block directory".into());
    }
    seek(reader, section.start)?;
    let count = u32::from_be_bytes(read_array(reader)?) as u64;
    let _aggregate_size = u64::from_be_bytes(read_array(reader)?);
    if count > (section.end - section.start - 12) / 16 {
        return Err("invalid MDict 3.0 block count".into());
    }

    let mut decompressed_offset = 0u64;
    let mut pos = section.start + 12;
    for _ in 0..count {
        if section.end - pos < 8 {
            return Err("truncated MDict 3.0 block descriptor".into());
        }
        let decompressed_size = u32::from_be_bytes(read_array(reader)?) as u64;
        let compressed_size = u32::from_be_bytes(read_array(reader)?) as u64;
        let file_offset = pos + 8;
        if compressed_size < 8 || compressed_size > section.end - file_offset {
            return Err("invalid MDict 3.0 block length".into());
        }
        if decompressed_size > MAX_RECORD_SIZE || compressed_size > MAX_RECORD_SIZE + 1024 * 1024 {
            return Err("MDict 3.0 block exceeds the supported size".into());
        }
        visit(reader, RecordBlock { file_offset, compressed_size, decompressed_offset, decompressed_size })?;
        decompressed_offset = decompressed_offset.checked_add(decompressed_size)
            .ok_or("MDict 3.0 record offsets overflow")?;
        pos = file_offset + compressed_size;
        seek(reader, pos)?;
    }
    if pos != section.end {
        return Err("MDict 3.0 data section length does not match its blocks".into());
    }
    Ok(decompressed_offset)
}

fn position(reader: &mut impl Seek) -> Res<u64> {
    reader.stream_position().map_err(|error| error.to_string())
}

fn seek(reader: &mut impl Seek, offset: u64) -> Res<()> {
    reader.seek(SeekFrom::Start(offset)).map(|_| ()).map_err(|error| error.to_string())
}

fn xor_prefix(bytes: &mut [u8], key: &[u8; 16]) {
    let mut previous = 0x36;
    for (index, byte) in bytes.iter_mut().enumerate() {
        let encrypted = *byte;
        *byte = encrypted.rotate_left(4) ^ previous ^ index as u8 ^ key[index % key.len()];
        previous = encrypted;
    }
}

// The MDict variant uses Salsa20/8 with a 128-bit key and a zero nonce.
fn salsa8_prefix(bytes: &mut [u8], key: &[u8; 16]) {
    let key: [u32; 4] = std::array::from_fn(|i| u32::from_le_bytes(key[i * 4..i * 4 + 4].try_into().unwrap()));
    let mut state = [
        0x6170_7865, key[0], key[1], key[2],
        key[3], 0x3120_646e, 0, 0,
        0, 0, 0x7962_2d36, key[0],
        key[1], key[2], key[3], 0x6b20_6574,
    ];
    for (counter, chunk) in bytes.chunks_mut(64).enumerate() {
        state[8] = counter as u32;
        let mut x = state;
        for _ in 0..4 {
            for [a, b, c, d] in [
                [0, 4, 8, 12], [5, 9, 13, 1], [10, 14, 2, 6], [15, 3, 7, 11],
                [0, 1, 2, 3], [5, 6, 7, 4], [10, 11, 8, 9], [15, 12, 13, 14],
            ] {
                x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
                x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
                x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
                x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
            }
        }
        let keystream = x.into_iter().zip(state)
            .flat_map(|(current, original)| current.wrapping_add(original).to_le_bytes());
        for (byte, key) in chunk.iter_mut().zip(keystream) {
            *byte ^= key;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;
    use flate2::{write::ZlibEncoder, Compression};
    use std::{fs, io::Write, time::SystemTime};

    fn zlib_block(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        let payload = encoder.finish().unwrap();
        let mut block = vec![2, 0, 0, 0];
        block.extend(adler2::adler32_slice(&payload).to_be_bytes());
        block.extend(payload);
        block
    }

    fn section(file: &mut Vec<u8>, tag: u32, blocks: &[(u32, Vec<u8>)]) {
        let payload_size: usize = blocks.iter().map(|(_, bytes)| 8 + bytes.len()).sum();
        file.extend(tag.to_be_bytes());
        file.extend((12 + payload_size as u64).to_be_bytes());
        file.extend((blocks.len() as u32).to_be_bytes());
        file.extend((payload_size as u64).to_be_bytes());
        for (size, bytes) in blocks {
            file.extend(size.to_be_bytes());
            file.extend((bytes.len() as u32).to_be_bytes());
            file.extend(bytes);
        }
    }

    fn archive(header: &[u8], key: &str, records: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut file = (header.len() as u32).to_be_bytes().to_vec();
        file.extend(header);
        file.extend(adler2::adler32_slice(header).to_le_bytes());
        let mut key_data = 0u64.to_be_bytes().to_vec();
        key_data.extend(key.as_bytes());
        key_data.push(0);
        section(&mut file, KEY_DATA, &[(key_data.len() as u32, zlib_block(&key_data))]);
        section(&mut file, 0x0400_0000, &[]);
        section(&mut file, RECORD_DATA, records);
        file
    }

    #[test]
    fn loads_v3_definitions_and_bundled_resources() {
        let dir = std::env::temp_dir().join(format!(
            "mdict-v3-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos(),
        ));
        fs::create_dir(&dir).unwrap();

        let mdx_header = b"<Dictionary GeneratedByEngineVersion=\"3.0\" UUID=\"fixture-uuid\" Title=\"Example\"/>";
        // Encrypted prefix produced with the reference XOR format and libxxhash.
        let first_record = vec![16, 5, 0, 0, 12, 147, 2, 255, 116, 34, 141, 192, 112, 108, 108, 111];
        let mdx = archive(mdx_header, "你好", &[(8, first_record), (5, zlib_block(b"</p>\0"))]);
        fs::write(dir.join("example.mdx"), mdx).unwrap();

        let mdd_header: Vec<u8> = "<Library_Data GeneratedByEngineVersion=\"3.0\" Encoding=\"UTF-16\" UUID=\"fixture-uuid\"/>\0"
            .encode_utf16().flat_map(u16::to_le_bytes).collect();
        // LZO block produced by liblzo2 with a prefix encrypted by the reference Salsa20/8.
        let resource_block = vec![33, 3, 0, 0, 4, 199, 1, 38, 221, 49, 239, 255, 17, 0, 0];
        let mdd = archive(&mdd_header, "\\声音.wav", &[(3, resource_block)]);
        fs::write(dir.join("example.mdd"), mdd).unwrap();

        let library = Library::load(&dir, Default::default()).unwrap();
        let definitions = library.lookup("你好");
        let html = library.definition(definitions[0].dict_id, "你好").map(|definition| definition.html);
        let resource = library.resource(0, "声音.wav");
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(definitions.len(), 1);
        assert_eq!(html.as_deref(), Some("<p>hello</p>"));
        assert_eq!(resource.as_deref(), Some([0, 1, 255].as_slice()));
    }

    #[test]
    fn matches_reference_salsa8_keystream() {
        let key = std::array::from_fn(|i| i as u8);
        let mut stream = [0; 72];
        salsa8_prefix(&mut stream, &key);
        let expected = concat!(
            "b944f975fa4f57828cd395ec502244c7ec8cc5c03b0855362712093a0f3e4d7fad",
            "253a30ae26c6a4d5533581684e4c9299f95b4a04d0e0fb045eecad98b9bed9f9",
            "7609f4e5fe4c02",
        );
        let actual: String = stream.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn rejects_corrupt_v3_block_and_section() {
        let decoder = BlockDecoder::new(None);
        let mut damaged = zlib_block(b"definition");
        damaged[8] ^= 1;
        assert!(decoder.decode(&damaged, 10).unwrap_err().contains("checksum"));

        let mut reader = std::io::Cursor::new([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        assert!(read_index(&mut reader, 12, &decoder).err().unwrap().contains("beyond the file"));
    }
}
