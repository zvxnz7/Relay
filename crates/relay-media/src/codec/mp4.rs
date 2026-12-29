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
pub(super) struct VideoRecord {
    pub length_size: usize,
    pub parameter_sets: Arc<[u8]>,
}

pub(super) fn avcc_from_moov(moov: &[u8]) -> Result<VideoRecord> {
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
        return avcc_record(data);
    }
    Err(MediaError::Codec(
        "fragmented MP4 has no H.264 configuration".into(),
    ))
}

/// MPEG-4 AVC configuration record shared by MP4 and the local FLV pipe.
pub(super) fn avcc_record(data: &[u8]) -> Result<VideoRecord> {
    if data.len() < 7 || data[0] != 1 {
        return Err(MediaError::Codec("invalid AVC configuration".into()));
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
    Ok(VideoRecord {
        length_size,
        parameter_sets: sets.into(),
    })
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
pub(super) fn annex_b(sample: &[u8], config: &VideoRecord) -> Result<(Vec<u8>, bool)> {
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
        let config = VideoRecord {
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

/// Some encoders place the AV1 sequence header in av1C, while others
/// include it in the first keyframe. Empty av1C is valid for fragmented output.
pub(super) fn av1c_from_moov(moov: &[u8]) -> Result<Option<VideoRecord>> {
    for (i, _) in moov.windows(4).enumerate().filter(|(_, w)| *w == b"av1C") {
        if i < 4 {
            continue;
        }
        let size = u32::from_be_bytes(moov[i - 4..i].try_into().unwrap()) as usize;
        let Some(end) = (i - 4).checked_add(size) else {
            continue;
        };
        let Some(data) = moov.get(i + 4..end) else {
            continue;
        };
        if data.is_empty() {
            return Ok(None);
        }
        if data.len() < 4 || data[0] != 0x81 {
            return Err(MediaError::Codec("invalid av1C record".into()));
        }
        return Ok(
            av1_sequence_header(&data[4..])?.map(|parameter_sets| VideoRecord {
                length_size: 0,
                parameter_sets,
            }),
        );
    }
    Err(MediaError::Codec(
        "fragmented MP4 has no AV1 configuration box".into(),
    ))
}

/// Extract VPS/SPS/PPS from the HEVC decoder configuration record.
pub(super) fn hvcc_from_moov(moov: &[u8]) -> Result<VideoRecord> {
    let i = moov
        .windows(4)
        .position(|w| w == b"hvcC")
        .ok_or_else(|| MediaError::Codec("fragmented MP4 has no HEVC configuration".into()))?;
    if i < 4 {
        return Err(MediaError::Codec("invalid hvcC box".into()));
    }
    let size = u32::from_be_bytes(moov[i - 4..i].try_into().unwrap()) as usize;
    let end = (i - 4)
        .checked_add(size)
        .ok_or_else(|| MediaError::Codec("invalid hvcC size".into()))?;
    let data = moov
        .get(i + 4..end)
        .filter(|d| d.len() >= 23 && d[0] == 1)
        .ok_or_else(|| MediaError::Codec("invalid hvcC record".into()))?;
    let length_size = usize::from(data[21] & 3) + 1;
    let mut pos = 23;
    let mut sets = Vec::new();
    let mut present = [false; 3];
    for _ in 0..data[22] {
        let header = *data
            .get(pos)
            .ok_or_else(|| MediaError::Codec("truncated hvcC array".into()))?;
        pos += 1;
        let count = data
            .get(pos..pos + 2)
            .ok_or_else(|| MediaError::Codec("truncated hvcC count".into()))?;
        let count = u16::from_be_bytes(count.try_into().unwrap());
        pos += 2;
        for _ in 0..count {
            let start = sets.len();
            append_parameter_set(data, &mut pos, &mut sets)?;
            let nal_type = header & 0x3f;
            if (32..=34).contains(&nal_type) {
                present[usize::from(nal_type - 32)] = true;
            } else {
                sets.truncate(start);
            }
        }
    }
    if !present.into_iter().all(|v| v) || sets.len() > 65536 {
        return Err(MediaError::Codec(
            "HEVC stream lacks valid VPS, SPS or PPS".into(),
        ));
    }
    Ok(VideoRecord {
        length_size,
        parameter_sets: sets.into(),
    })
}

/// Convert a length-prefixed HEVC sample to Annex B without interpreting pictures.
pub(super) fn hevc_annex_b(sample: &[u8], config: &VideoRecord) -> Result<(Vec<u8>, bool)> {
    let mut pos = 0;
    let mut data = Vec::with_capacity(sample.len() + config.parameter_sets.len());
    let mut keyframe = false;
    while pos < sample.len() {
        let len_bytes = sample
            .get(pos..pos + config.length_size)
            .ok_or_else(|| MediaError::Codec("truncated HEVC NAL length".into()))?;
        let len = len_bytes
            .iter()
            .fold(0usize, |n, b| (n << 8) | usize::from(*b));
        pos += config.length_size;
        if len < 2 {
            return Err(MediaError::Codec("invalid HEVC NAL".into()));
        }
        let nal = sample
            .get(
                pos..pos
                    .checked_add(len)
                    .ok_or_else(|| MediaError::Codec("invalid HEVC NAL size".into()))?,
            )
            .ok_or_else(|| MediaError::Codec("truncated HEVC NAL".into()))?;
        let kind = (nal[0] >> 1) & 0x3f;
        keyframe |= (16..=21).contains(&kind);
        data.extend_from_slice(&[0, 0, 0, 1]);
        data.extend_from_slice(nal);
        pos += len;
    }
    if keyframe {
        let mut with_config = config.parameter_sets.to_vec();
        with_config.extend_from_slice(&data);
        data = with_config;
    }
    Ok((data, keyframe))
}

fn child_box<'a>(data: &'a [u8], kind: &[u8; 4]) -> Result<Option<&'a [u8]>> {
    let mut pos = 0;
    while pos < data.len() {
        let header = data
            .get(pos..pos + 8)
            .ok_or_else(|| MediaError::Codec("truncated MP4 child".into()))?;
        let size = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        if size < 8 {
            return Err(MediaError::Codec("invalid MP4 child length".into()));
        }
        let end = pos
            .checked_add(size)
            .ok_or_else(|| MediaError::Codec("invalid MP4 child size".into()))?;
        let child = data
            .get(pos + 8..end)
            .ok_or_else(|| MediaError::Codec("truncated MP4 child".into()))?;
        if &header[4..8] == kind {
            return Ok(Some(child));
        }
        pos = end;
    }
    Ok(None)
}

/// Read the sync-sample flag of our one-sample-per-fragment MP4 output.
pub(super) fn fragment_keyframe(moof: &[u8]) -> Result<bool> {
    let traf = child_box(moof, b"traf")?.ok_or_else(|| MediaError::Codec("missing traf".into()))?;
    let tfhd = child_box(traf, b"tfhd")?.ok_or_else(|| MediaError::Codec("missing tfhd".into()))?;
    let trun = child_box(traf, b"trun")?.ok_or_else(|| MediaError::Codec("missing trun".into()))?;
    if tfhd.len() < 8 || trun.len() < 8 {
        return Err(MediaError::Codec("truncated fragment header".into()));
    }
    let flags = u32::from_be_bytes(tfhd[..4].try_into().unwrap()) & 0xffffff;
    let mut pos = 8;
    for (flag, size) in [(1, 8), (2, 4), (8, 4), (16, 4)] {
        if flags & flag != 0 {
            pos += size;
        }
    }
    let default_flags = if flags & 32 != 0 {
        Some(u32::from_be_bytes(
            tfhd.get(pos..pos + 4)
                .ok_or_else(|| MediaError::Codec("truncated tfhd flags".into()))?
                .try_into()
                .unwrap(),
        ))
    } else {
        None
    };
    let flags = u32::from_be_bytes(trun[..4].try_into().unwrap()) & 0xffffff;
    let count = u32::from_be_bytes(trun[4..8].try_into().unwrap());
    if count != 1 {
        return Err(MediaError::Codec("expected one sample per fragment".into()));
    }
    let mut pos = 8 + if flags & 1 != 0 { 4 } else { 0 };
    let sample_flags = if flags & 4 != 0 {
        Some(u32::from_be_bytes(
            trun.get(pos..pos + 4)
                .ok_or_else(|| MediaError::Codec("truncated first sample flags".into()))?
                .try_into()
                .unwrap(),
        ))
    } else if flags & 0x400 != 0 {
        if flags & 0x100 != 0 {
            pos += 4;
        }
        if flags & 0x200 != 0 {
            pos += 4;
        }
        Some(u32::from_be_bytes(
            trun.get(pos..pos + 4)
                .ok_or_else(|| MediaError::Codec("truncated sample flags".into()))?
                .try_into()
                .unwrap(),
        ))
    } else {
        default_flags
    };
    let flags = sample_flags.ok_or_else(|| MediaError::Codec("missing sample flags".into()))?;
    Ok(flags & 0x10000 == 0 && (flags >> 24) & 3 == 2)
}

/// Find the sequence-header OBU in a bounded low-overhead AV1 sample.
/// FFmpeg may emit an empty av1C in an empty_moov stream, so the first
/// keyframe carries the sequence header needed by a raw OBU decoder.
pub(super) fn av1_sequence_header(sample: &[u8]) -> Result<Option<Arc<[u8]>>> {
    let mut pos = 0;
    while pos < sample.len() {
        let start = pos;
        let header = sample[pos];
        pos += 1;
        if header & 0x81 != 0 || header & 2 == 0 {
            return Err(MediaError::Codec("invalid AV1 OBU header".into()));
        }
        let kind = (header >> 3) & 15;
        if header & 4 != 0 {
            if pos >= sample.len() {
                return Err(MediaError::Codec("truncated AV1 OBU extension".into()));
            }
            pos += 1;
        }
        let mut len = 0usize;
        let mut done = false;
        for shift in (0..56).step_by(7) {
            let byte = *sample
                .get(pos)
                .ok_or_else(|| MediaError::Codec("truncated AV1 OBU length".into()))?;
            pos += 1;
            len |= usize::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                done = true;
                break;
            }
        }
        if !done {
            return Err(MediaError::Codec("oversized AV1 OBU length".into()));
        }
        let end = pos
            .checked_add(len)
            .ok_or_else(|| MediaError::Codec("invalid AV1 OBU length".into()))?;
        if end > sample.len() {
            return Err(MediaError::Codec("truncated AV1 OBU".into()));
        }
        if kind == 1 {
            if end - start > 65536 {
                return Err(MediaError::Codec("AV1 sequence header too large".into()));
            }
            return Ok(Some(Arc::from(&sample[start..end])));
        }
        pos = end;
    }
    Ok(None)
}

#[cfg(test)]
mod advanced_tests {
    use super::*;
    #[test]
    fn hevc_samples_require_complete_nals_and_include_parameter_sets() {
        let config = VideoRecord {
            length_size: 4,
            parameter_sets: Arc::from([0, 0, 0, 1, 0x40, 1]),
        };
        let (data, key) = hevc_annex_b(&[0, 0, 0, 2, 0x26, 1], &config).unwrap();
        assert!(key);
        assert_eq!(data, [0, 0, 0, 1, 0x40, 1, 0, 0, 0, 1, 0x26, 1]);
        assert!(hevc_annex_b(&[0, 0, 0, 9, 0x26, 1], &config).is_err());
        assert!(hevc_annex_b(&[0, 0, 0, 1, 0x26], &config).is_err());
    }
    #[test]
    fn av1_configuration_can_be_empty_or_contain_a_sequence_header() {
        assert!(av1c_from_moov(b"\x00\x00\x00\x08av1C").unwrap().is_none());
        let record = av1c_from_moov(b"\x00\x00\x00\x10av1C\x81\x00\x00\x00\x0a\x02\x42\x23")
            .unwrap()
            .unwrap();
        assert_eq!(record.parameter_sets.as_ref(), &[0x0a, 2, 0x42, 0x23]);
        assert!(av1c_from_moov(b"\x00\x00\x00\x0cav1C\x00\x00\x00\x00").is_err());
    }
    #[test]
    fn av1_sequence_headers_are_bounded_and_validated() {
        assert_eq!(
            av1_sequence_header(&[0x0a, 2, 0x42, 0x23])
                .unwrap()
                .unwrap()
                .as_ref(),
            &[0x0a, 2, 0x42, 0x23]
        );
        assert!(av1_sequence_header(&[0x0a, 0x80]).is_err());
        assert!(av1_sequence_header(&[0x0a, 4, 0]).is_err());
        assert!(av1_sequence_header(&[0x8a, 0]).is_err());
        assert!(av1_sequence_header(&[0x12, 0]).unwrap().is_none());
    }
}
