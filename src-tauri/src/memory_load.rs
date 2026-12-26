//! Память и нагрузка сервера из `/proc`: общий слой «Обзора» и центра проблем.
//! Чего сервер не сообщил, остаётся `None`, а не нулём.

use crate::models::{MemoryStats, SwapStats};

/// Средняя нагрузка за 1, 5 и 15 минут из `/proc/loadavg`. `None`, если трёх
/// чисел в начале строки нет.
pub(crate) fn parse_load_averages(value: &str) -> Option<[f64; 3]> {
    let mut fields = value.split_whitespace().map(str::parse::<f64>);
    let mut next = || {
        fields
            .next()?
            .ok()
            .filter(|load| load.is_finite() && *load >= 0.0)
    };
    Some([next()?, next()?, next()?])
}

/// Читает память из `/proc/meminfo`. На ядрах без `MemAvailable` доступная память
/// оценивается по остальным строкам. `None`, если общего объёма в выводе нет.
pub(crate) fn parse_memory(value: &str) -> Option<MemoryStats> {
    let mut total = 0;
    let mut available = 0;
    let mut free = 0;
    let mut buffers = 0;
    let mut cached = 0;
    let mut reclaimable = 0;
    let mut shared = 0;
    for line in value.lines() {
        let mut fields = line.split_whitespace();
        let Some(label) = fields.next() else { continue };
        let amount = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024;
        match label {
            "MemTotal:" => total = amount,
            "MemAvailable:" => available = amount,
            "MemFree:" => free = amount,
            "Buffers:" => buffers = amount,
            "Cached:" => cached = amount,
            "SReclaimable:" => reclaimable = amount,
            "Shmem:" => shared = amount,
            _ => {}
        }
    }
    if available == 0 {
        available = free
            .saturating_add(buffers)
            .saturating_add(cached)
            .saturating_add(reclaimable)
            .saturating_sub(shared)
            .min(total);
    }
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(available);
    Some(MemoryStats {
        used_bytes: used,
        free_bytes: available,
        total_bytes: total,
        percent: used as f64 / total as f64 * 100.0,
    })
}

/// Читает подкачку из `/proc/meminfo`. `None`, если строки `SwapTotal` нет:
/// сведений о подкачке не получено. Нулевой объём значит, что её нет.
pub(crate) fn parse_swap(value: &str) -> Option<SwapStats> {
    let mut total = None;
    let mut free = 0;
    for line in value.lines() {
        let mut fields = line.split_whitespace();
        let Some(label) = fields.next() else { continue };
        let amount = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024;
        match label {
            "SwapTotal:" => total = Some(amount),
            "SwapFree:" => free = amount,
            _ => {}
        }
    }
    let total = total?;
    let used = total.saturating_sub(free);
    Some(SwapStats {
        used_bytes: used,
        total_bytes: total,
        percent: if total == 0 {
            0.0
        } else {
            used as f64 / total as f64 * 100.0
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Память считается по `MemAvailable`, а на старых ядрах — по сумме
    /// свободной, буферов и кеша без общей.
    #[test]
    fn memory_is_read_with_and_without_the_available_line() {
        let memory = parse_memory(
            "MemTotal:        6044512 kB\nMemFree:          397316 kB\nMemAvailable:    1743824 kB\nBuffers:          135576 kB\nCached:          1175656 kB\nSwapCached:        23448 kB\nShmem:            147488 kB\nSReclaimable:     378096 kB\n",
        )
        .unwrap();
        assert_eq!(memory.total_bytes, 6_044_512 * 1024);
        assert_eq!(memory.free_bytes, 1_743_824 * 1024);
        assert_eq!(memory.used_bytes, (6_044_512 - 1_743_824) * 1024);
        assert!((memory.percent - 71.15).abs() < 0.01, "{}", memory.percent);
        let old = parse_memory(
            "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 200 kB\nShmem: 30 kB\nSReclaimable: 20 kB\n",
        )
        .unwrap();
        assert_eq!(old.free_bytes, 340 * 1024);
    }

    /// Без общего объёма память не выдумывается: нулей вместо неизвестного нет.
    #[test]
    fn memory_that_was_not_reported_is_not_made_up() {
        assert!(parse_memory("").is_none());
        assert!(parse_memory("cat: /proc/meminfo: Permission denied\n").is_none());
        assert!(parse_memory("MemFree: 100 kB\nSwapTotal: 0 kB\n").is_none());
    }

    /// Подкачка есть, подкачки нет и сведений о подкачке нет — три разных ответа.
    #[test]
    fn swap_is_read() {
        let swap =
            parse_swap("SwapCached: 23448 kB\nSwapTotal: 1000 kB\nSwapFree: 750 kB\n").unwrap();
        assert_eq!(
            (swap.total_bytes, swap.used_bytes),
            (1000 * 1024, 250 * 1024)
        );
        assert_eq!(swap.percent, 25.0);
        let none = parse_swap("MemTotal: 5 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n").unwrap();
        assert_eq!((none.total_bytes, none.percent), (0, 0.0));
        assert!(parse_swap("MemTotal: 5 kB\n").is_none());
        assert!(parse_swap("").is_none());
    }

    /// Средняя нагрузка — первые три числа `/proc/loadavg`; без них её нет.
    #[test]
    fn load_averages_are_the_first_three_numbers() {
        assert_eq!(
            parse_load_averages("0.19 0.22 0.46 11/495 21"),
            Some([0.19, 0.22, 0.46])
        );
        assert_eq!(parse_load_averages(""), None);
        assert_eq!(parse_load_averages("0.19 0.22"), None);
        assert_eq!(parse_load_averages("0.19 x 0.46"), None);
        assert_eq!(parse_load_averages("0.19 -1 0.46"), None);
        assert_eq!(parse_load_averages("NaN 0.2 0.3"), None);
    }
}
