//! Immediate frame boundaries for the local FFmpeg process only.
//! Accept only video-only AVC tags with no composition offset. The
//! transport and recording formats still consume the same Annex B frames.
use super::{
    ffmpeg,
    mp4::{self, VideoRecord},
};
use crate::{MediaError, Result};
use std::{
    ffi::OsString,
    io::{self, Read},
    sync::OnceLock,
};

pub(super) fn available() -> Result<bool> {
    static SUPPORT: OnceLock<(OsString, bool)> = OnceLock::new();
    let mut command = ffmpeg();
    let program = command.get_program().to_owned();
    if let Some((cached, supported)) = SUPPORT.get()
        && *cached == program
    {
        return Ok(*supported);
    }
    // Keep the fragmented MP4 path on minimal Linux and older builds.
    let output = command.args(["-hide_banner", "-h", "muxer=flv"]).output()?;
    let help = String::from_utf8_lossy(&output.stdout);
    let supported = output.status.success()
        && ["no_metadata", "no_sequence_end", "no_duration_filesize"]
            .iter()
            .all(|flag| help.contains(flag));
    SUPPORT.get_or_init(|| (program, supported));
    Ok(supported)
}

pub(super) fn read_header(reader: &mut impl Read) -> Result<()> {
    let mut header = [0; 13];
    reader.read_exact(&mut header)?;
    // Version 1, video only, nine-byte header and PreviousTagSize0.
    if &header != b"FLV\x01\x01\0\0\0\x09\0\0\0\0" {
        return Err(MediaError::Codec(
            "unexpected FFmpeg AVC pipe header".into(),
        ));
    }
    Ok(())
}

pub(super) fn read_sample(
    reader: &mut impl Read,
    config: &mut Option<VideoRecord>,
) -> Result<Option<(Vec<u8>, bool)>> {
    loop {
        let mut header = [0; 16];
        match reader.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
            Ok(_) => {}
        }
        reader.read_exact(&mut header[1..])?;
        // Video tag, 24-bit payload size (strictly below 16 MiB), StreamID
        // zero, AVC key/inter picture, no B-frame composition time.
        let len = u32::from_be_bytes([0, header[1], header[2], header[3]]);
        if header[0] != 9
            || len <= 5
            || header[8..11] != [0; 3]
            || !matches!(header[11], 0x17 | 0x27)
            || header[13..] != [0; 3]
        {
            return Err(MediaError::Codec("unexpected FFmpeg AVC video tag".into()));
        }
        let mut data = vec![0; len as usize - 5];
        reader.read_exact(&mut data)?;
        let mut previous = [0; 4];
        reader.read_exact(&mut previous)?;
        if u32::from_be_bytes(previous) != 11 + len {
            return Err(MediaError::Codec("invalid AVC video tag length".into()));
        }
        match header[12] {
            0 => *config = Some(mp4::avcc_record(&data)?),
            1 => {
                let record = config
                    .as_ref()
                    .ok_or_else(|| MediaError::Codec("AVC picture before configuration".into()))?;
                return mp4::annex_b(&data, record).map(Some);
            }
            _ => return Err(MediaError::Codec("unexpected AVC packet type".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tag(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut bytes = vec![
            9,
            0,
            0,
            (payload.len() + 5) as u8,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0x17,
            kind,
            0,
            0,
            0,
        ];
        bytes.extend_from_slice(payload);
        bytes.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        bytes
    }
    #[test]
    fn configuration_and_one_frame_do_not_require_a_following_tag() {
        let mut bytes = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
        bytes.extend(tag(0, &[1, 66, 0, 30, 255, 225, 0, 1, 0x67, 1, 0, 1, 0x68]));
        bytes.extend(tag(1, &[0, 0, 0, 2, 0x65, 1]));
        let mut reader = &bytes[..];
        let mut config = None;
        read_header(&mut reader).unwrap();
        let (bytes, key) = read_sample(&mut reader, &mut config).unwrap().unwrap();
        assert!(key);
        assert_eq!(
            bytes,
            [0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x68, 0, 0, 0, 1, 0x65, 1]
        );
        assert!(read_sample(&mut reader, &mut config).unwrap().is_none());
    }
    #[test]
    fn rejects_missing_configuration_truncation_and_invalid_tags() {
        assert!(read_header(&mut &[0; 13][..]).is_err());
        let sample = tag(1, &[0, 0, 0, 1, 0x65]);
        assert!(read_sample(&mut &sample[..], &mut None).is_err());
        let config = tag(0, &[1, 66, 0, 30, 255, 225, 0, 1, 0x67, 1, 0, 1, 0x68]);
        for end in 1..config.len() {
            assert!(read_sample(&mut &config[..end], &mut None).is_err());
        }
        for i in [0, 3, 8, 11, 12, 14, config.len() - 1] {
            let mut corrupted = config.clone();
            corrupted[i] = 0xFF;
            assert!(read_sample(&mut &corrupted[..], &mut None).is_err());
        }
    }
}
