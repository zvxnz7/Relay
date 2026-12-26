//! Read the small subset of fragmented MP4 produced by our FFmpeg command.
//! Each fragment contains one video sample. No general-purpose MP4 parsing is intended.
use crate::{MediaError, Result};
use std::{
    io::{self, Read},
    sync::Arc,
};

const MAX_BOX: usize = 128 * 1024 * 1024;

pub(super) fn read_box(reader: &mut impl Read) -> Result<Option<([u8; 4], Vec<u8>)>> {
    let mut header = [0u8; 8];
    match reader.read(&mut header[..1]) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::Interrupted => return read_box(reader),
        Err(e) => return Err(e.into()),
    }
    reader.read_exact(&mut header[1..])?;
    let mut size = u32::from_be_bytes(header[..4].try_into().unwrap()) as u64;
    let kind = header[4..8].try_into().unwrap();
    let header_len = if size == 1 {
        let mut extended = [0; 8];
        reader.read_exact(&mut extended)?;
        size = u64::from_be_bytes(extended);
        16
    } else {
        8
    };
    if size < header_len || size - header_len > MAX_BOX as u64 {
        return Err(MediaError::Codec(format!(
            "invalid fragmented MP4 box length {size}"
        )));
    }
    let mut payload = vec![0; (size - header_len) as usize];
    reader.read_exact(&mut payload)?;
    Ok(Some((kind, payload)))
}

#[derive(Clone, Debug)]
pub(super) struct AvcConfig {
    pub length_size: usize,
    pub parameter_sets: Arc<[u8]>,
}

pub(super) fn avcc_from_moov(moov: &[u8]) -> Result<AvcConfig> {
    // Locate the avcC child in the video sample entry and validate its declared length.
    for (i, _) in moov.windows(4).enumerate().filter(|(_, w)| *w == b"avcC") {
        if i < 4 {
            continue;
        }
        let size = u32::from_be_bytes(moov[i - 4..i].try_into().unwrap()) as usize;
        if size < 12 || i - 4 + size > moov.len() {
            continue;
        }
        let data = &moov[i + 4..i - 4 + size];
        if data[0] != 1 {
            continue;
        }
        let length_size = usize::from(data[4] & 3) + 1;
        let mut pos = 6;
        let mut sets = Vec::new();
        let sps_count = data[5] & 31;
        for _ in 0..sps_count {
            append_parameter_set(data, &mut pos, &mut sets)?;
        }
        let pps_count = *data
            .get(pos)
            .ok_or_else(|| MediaError::Codec("truncated avcC PPS count".into()))?;
        pos += 1;
        for _ in 0..pps_count {
            append_parameter_set(data, &mut pos, &mut sets)?;
        }
        if sps_count == 0 || pps_count == 0 {
            return Err(MediaError::Codec("H.264 stream lacks SPS or PPS".into()));
        }
        return Ok(AvcConfig {
            length_size,
            parameter_sets: sets.into(),
        });
    }
    Err(MediaError::Codec(
        "fragmented MP4 has no H.264 configuration".into(),
    ))
}

fn append_parameter_set(data: &[u8], pos: &mut usize, output: &mut Vec<u8>) -> Result<()> {
    let length = data
        .get(*pos..*pos + 2)
        .ok_or_else(|| MediaError::Codec("truncated avcC".into()))?;
    let length = u16::from_be_bytes(length.try_into().unwrap()) as usize;
    *pos += 2;
    let value = data
        .get(*pos..*pos + length)
        .ok_or_else(|| MediaError::Codec("truncated parameter set".into()))?;
    output.extend_from_slice(&[0, 0, 0, 1]);
    output.extend_from_slice(value);
    *pos += length;
    Ok(())
}

/// Convert one length-prefixed AVC sample to an Annex B access unit.
pub(super) fn annex_b(sample: &[u8], config: &AvcConfig) -> Result<(Vec<u8>, bool)> {
    let mut pos = 0;
    let mut data = Vec::with_capacity(sample.len() + config.parameter_sets.len());
    let mut keyframe = false;
    while pos < sample.len() {
        let len_bytes = sample
            .get(pos..pos + config.length_size)
            .ok_or_else(|| MediaError::Codec("truncated AVC NAL length".into()))?;
        let len = len_bytes
            .iter()
            .fold(0usize, |n, b| (n << 8) | usize::from(*b));
        pos += config.length_size;
        if len == 0 {
            return Err(MediaError::Codec("empty AVC NAL".into()));
        }
        let nal = sample
            .get(pos..pos + len)
            .ok_or_else(|| MediaError::Codec("truncated AVC NAL".into()))?;
        keyframe |= nal[0] & 31 == 5;
        data.extend_from_slice(&[0, 0, 0, 1]);
        data.extend_from_slice(nal);
        pos += len;
    }
    if keyframe {
        let mut with_config = Vec::with_capacity(config.parameter_sets.len() + data.len());
        with_config.extend_from_slice(&config.parameter_sets);
        with_config.extend_from_slice(&data);
        data = with_config;
    }
    Ok((data, keyframe))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converts_idr_and_rejects_truncation() {
        let config = AvcConfig {
            length_size: 4,
            parameter_sets: Arc::from([0, 0, 0, 1, 0x67]),
        };
        let (data, idr) = annex_b(&[0, 0, 0, 2, 0x65, 3], &config).unwrap();
        assert!(idr);
        assert_eq!(data, [0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x65, 3]);
        assert!(annex_b(&[0, 0, 0, 5, 0x65], &config).is_err());
    }
    #[test]
    fn rejects_invalid_boxes() {
        assert!(read_box(&mut &b"\x00\x00\x00\x04moov"[..]).is_err());
        assert!(read_box(&mut &b""[..]).unwrap().is_none());
    }
}
