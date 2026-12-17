//! Versioned record codec only. File ownership, fsync and replay policy follow later.
pub(crate) const HEADER: usize = 28;
pub const MAX_KEY_BYTES: usize = 64 * 1024;
pub const MAX_VALUE_BYTES: usize = 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Record {
    pub sequence: u64,
    pub key: Vec<u8>,
    pub value: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Magic,
    Version,
    Kind,
    Reserved,
    Sequence,
    Length,
    Checksum,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decoded {
    Complete { record: Record, consumed: usize },
    Incomplete,
}

// IEEE CRC-32; corruption detection, not authentication.
fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

pub fn encode(record: &Record) -> Result<Vec<u8>, Error> {
    let value = record.value.as_deref().unwrap_or_default();
    if record.sequence == 0 {
        return Err(Error::Sequence);
    }
    if record.key.len() > MAX_KEY_BYTES || value.len() > MAX_VALUE_BYTES {
        return Err(Error::Length);
    }
    let mut out = Vec::with_capacity(HEADER + record.key.len() + value.len() + 4);
    out.extend_from_slice(b"STWL");
    out.extend_from_slice(&[1, if record.value.is_some() { 1 } else { 2 }, 0, 0]);
    out.extend_from_slice(&record.sequence.to_le_bytes());
    out.extend_from_slice(&(record.key.len() as u32).to_le_bytes());
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    // Protect lengths independently so a flipped length cannot masquerade as a torn payload.
    out.extend_from_slice(&checksum(&out).to_le_bytes());
    out.extend_from_slice(&record.key);
    out.extend_from_slice(value);
    out.extend_from_slice(&checksum(&out).to_le_bytes());
    Ok(out)
}

/// Decode one prefix; leave concatenated records to the caller. Lengths are
/// checked before copying payloads. Incomplete does not authorize appending or
/// skipping data; the later file-recovery layer must decide tail policy.
pub fn decode(input: &[u8]) -> Result<Decoded, Error> {
    if input.len() < HEADER {
        return Ok(Decoded::Incomplete);
    }
    let (sequence, key_len, value_len) = header(&input[..HEADER])?;
    let end = HEADER + key_len + value_len;
    if input.len() < end + 4 {
        return Ok(Decoded::Incomplete);
    }
    if checksum(&input[..end]) != u32::from_le_bytes(input[end..end + 4].try_into().unwrap()) {
        return Err(Error::Checksum);
    }
    let record = Record {
        sequence,
        key: input[HEADER..HEADER + key_len].to_vec(),
        value: (input[5] == 1).then(|| input[HEADER + key_len..end].to_vec()),
    };
    Ok(Decoded::Complete {
        record,
        consumed: end + 4,
    })
}

fn header(input: &[u8]) -> Result<(u64, usize, usize), Error> {
    if &input[..4] != b"STWL" {
        return Err(Error::Magic);
    }
    if input[4] != 1 {
        return Err(Error::Version);
    }
    if input[5] != 1 && input[5] != 2 {
        return Err(Error::Kind);
    }
    if input[6..8] != [0, 0] {
        return Err(Error::Reserved);
    }
    let sequence = u64::from_le_bytes(input[8..16].try_into().unwrap());
    if sequence == 0 {
        return Err(Error::Sequence);
    }
    let key_len = u32::from_le_bytes(input[16..20].try_into().unwrap()) as usize;
    let value_len = u32::from_le_bytes(input[20..24].try_into().unwrap()) as usize;
    if key_len > MAX_KEY_BYTES || value_len > MAX_VALUE_BYTES || (input[5] == 2 && value_len != 0) {
        return Err(Error::Length);
    }
    if checksum(&input[..24]) != u32::from_le_bytes(input[24..28].try_into().unwrap()) {
        return Err(Error::Checksum);
    }
    Ok((sequence, key_len, value_len))
}

pub(crate) fn frame_len(bytes: &[u8; HEADER]) -> Result<usize, Error> {
    let (_, key, value) = header(bytes)?;
    Ok(HEADER + key + value + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_external_standard_vector() {
        assert_eq!(checksum(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn put_delete_empty_values_and_concatenated_records() {
        for value in [Some(vec![0, 255]), Some(Vec::new()), None] {
            let record = Record {
                sequence: 0x0102030405060708,
                key: vec![0, 255],
                value,
            };
            let bytes = encode(&record).unwrap();
            assert_eq!(&bytes[8..16], &[8, 7, 6, 5, 4, 3, 2, 1]);
            let mut joined = bytes.clone();
            joined.extend_from_slice(&bytes);
            assert_eq!(
                decode(&joined),
                Ok(Decoded::Complete {
                    record,
                    consumed: bytes.len()
                })
            );
        }
    }

    #[test]
    fn every_short_prefix_is_incomplete_and_payload_corruption_is_rejected() {
        let bytes = encode(&Record {
            sequence: 1,
            key: b"key".to_vec(),
            value: Some(b"value".to_vec()),
        })
        .unwrap();
        for length in 0..bytes.len() {
            assert_eq!(decode(&bytes[..length]), Ok(Decoded::Incomplete));
        }
        let mut changed_length = bytes.clone();
        changed_length[20] ^= 8;
        assert_eq!(decode(&changed_length), Err(Error::Checksum));
        for index in HEADER..bytes.len() {
            let mut bad = bytes.clone();
            bad[index] ^= 1;
            assert_eq!(decode(&bad), Err(Error::Checksum));
        }
    }

    #[test]
    fn invalid_headers_are_rejected_before_payload_allocation() {
        let bytes = encode(&Record {
            sequence: 1,
            key: Vec::new(),
            value: None,
        })
        .unwrap();
        for (offset, byte, error) in [
            (0, 0, Error::Magic),
            (4, 2, Error::Version),
            (5, 3, Error::Kind),
            (6, 1, Error::Reserved),
            (8, 0, Error::Sequence),
        ] {
            let mut bad = bytes.clone();
            bad[offset] = byte;
            assert_eq!(decode(&bad), Err(error));
        }
        for offset in [16, 20] {
            let mut bad = bytes.clone();
            bad[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert_eq!(decode(&bad), Err(Error::Length));
        }
        let mut delete_with_value = bytes;
        delete_with_value[20] = 1;
        assert_eq!(decode(&delete_with_value), Err(Error::Length));
    }

    #[test]
    fn size_limits_and_reserved_sequence_apply_on_encode() {
        let mut record = Record {
            sequence: 0,
            key: Vec::new(),
            value: None,
        };
        assert_eq!(encode(&record), Err(Error::Sequence));
        record.sequence = 1;
        record.key = vec![1; MAX_KEY_BYTES];
        record.value = Some(vec![2; MAX_VALUE_BYTES]);
        let bytes = encode(&record).unwrap();
        assert_eq!(
            decode(&bytes),
            Ok(Decoded::Complete {
                consumed: bytes.len(),
                record
            })
        );
        let oversized = Record {
            sequence: 1,
            key: vec![0; MAX_KEY_BYTES + 1],
            value: None,
        };
        assert_eq!(encode(&oversized), Err(Error::Length));
    }
}
