//! Адреса в том виде, в каком их печатает ядро Linux в `/proc/net`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Читает адрес: ядро печатает его словами по четыре байта в порядке
/// процессора. Адрес IPv4 внутри IPv6 становится обычным IPv4.
pub(crate) fn kernel_address(hex: &str, big_endian: bool) -> Option<IpAddr> {
    let word = |from: usize| {
        let word = u32::from_str_radix(hex.get(from..from + 8)?, 16).ok()?;
        Some(if big_endian {
            word.to_be_bytes()
        } else {
            word.to_le_bytes()
        })
    };
    match hex.len() {
        8 => Some(IpAddr::V4(Ipv4Addr::from(word(0)?))),
        32 => {
            let mut bytes = [0u8; 16];
            for part in 0..4 {
                bytes[part * 4..part * 4 + 4].copy_from_slice(&word(part * 8)?);
            }
            Some(Ipv6Addr::from(bytes).to_canonical())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Адреса ядра: порядок байт процессора, полный IPv6, IPv4 внутри IPv6.
    #[test]
    fn kernel_addresses_are_read() {
        let read =
            |hex: &str, big: bool| kernel_address(hex, big).map(|address| address.to_string());
        assert_eq!(read("0100007F", false).as_deref(), Some("127.0.0.1"));
        assert_eq!(read("7F000001", true).as_deref(), Some("127.0.0.1"));
        let full = "fd12:3456:789a:bcde:f012:3456:789a:bcde";
        assert_eq!(
            read("563412FDDEBC9A78563412F0DEBC9A78", false).as_deref(),
            Some(full)
        );
        assert_eq!(
            read("FD123456789ABCDEF0123456789ABCDE", true).as_deref(),
            Some(full)
        );
        assert_eq!(
            read("0000000000000000FFFF00000900007F", false).as_deref(),
            Some("127.0.0.9")
        );
        for odd in ["", "0100", "ZZ00007F", "0100007F0100007F", "é00007F"] {
            assert_eq!(read(odd, false), None, "{odd}");
        }
    }
}
