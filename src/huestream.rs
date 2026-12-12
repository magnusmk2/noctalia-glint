//! HueStream v2 datagram encoding (Hue Entertainment API).
//!
//! Layout: "HueStream", version 02 00, sequence, 00 00, colour space (00 = RGB),
//! 00, the 36-character entertainment configuration id, then 7 bytes per channel:
//! channel id followed by three big-endian u16 components.

pub const MAX_CHANNELS: usize = 20;
const HEADER_LEN: usize = 52;

/// Encode one RGB frame into `buf` (cleared first). Returns false for an invalid
/// area id; channels beyond the protocol limit are dropped.
pub fn encode_rgb(buf: &mut Vec<u8>, area_id: &str, seq: u8, channels: &[(u8, [u16; 3])]) -> bool {
    if area_id.len() != 36 || !area_id.is_ascii() {
        return false;
    }
    buf.clear();
    buf.extend_from_slice(b"HueStream");
    buf.extend_from_slice(&[0x02, 0x00, seq, 0x00, 0x00, 0x00, 0x00]);
    buf.extend_from_slice(area_id.as_bytes());
    debug_assert_eq!(buf.len(), HEADER_LEN);
    for (id, rgb) in channels.iter().take(MAX_CHANNELS) {
        buf.push(*id);
        for c in rgb {
            buf.extend_from_slice(&c.to_be_bytes());
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    const AREA: &str = "00000000-0000-4000-8000-0000000000aa";

    #[test]
    fn matches_reference_layout() {
        let mut buf = Vec::new();
        assert!(encode_rgb(&mut buf, AREA, 7, &[(0, [0xFFFF, 0x0101, 0]), (2, [1, 2, 3])]));
        assert_eq!(buf.len(), 52 + 14);
        assert_eq!(&buf[..9], b"HueStream");
        assert_eq!(&buf[9..16], &[2, 0, 7, 0, 0, 0, 0]);
        assert_eq!(&buf[16..52], AREA.as_bytes());
        assert_eq!(&buf[52..59], &[0, 0xFF, 0xFF, 0x01, 0x01, 0, 0]);
        assert_eq!(&buf[59..66], &[2, 0, 1, 0, 2, 0, 3]);
    }

    #[test]
    fn rejects_bad_id_and_caps_channels() {
        let mut buf = Vec::new();
        assert!(!encode_rgb(&mut buf, "short", 0, &[]));
        let many: Vec<_> = (0..30u8).map(|i| (i, [0; 3])).collect();
        assert!(encode_rgb(&mut buf, AREA, 0, &many));
        assert_eq!(buf.len(), 52 + 7 * MAX_CHANNELS);
    }
}
