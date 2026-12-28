//! Память и нагрузка сервера из `/proc`: общий слой «Обзора» и центра проблем.
//! Чего сервер не сообщил, остаётся `None`, а не нулём.

use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStats {
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapStats {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
}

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

/// Строки `/proc/meminfo`: объём в байтах по имени строки. Строка без числа
/// считается отсутствующей.
pub(crate) struct MemoryTable<'a>(HashMap<&'a str, u64>);

impl<'a> MemoryTable<'a> {
    /// Собирает таблицу. Ядро пишет `кБ`, а считает по 1024 байта.
    pub(crate) fn read(lines: &[&'a str]) -> Self {
        let amount = |line: &&'a str| {
            let (name, value) = line.split_once(':')?;
            let units = value.split_whitespace().next()?.parse::<u64>().ok()?;
            Some((name, units.checked_mul(1024)?))
        };
        Self(lines.iter().filter_map(amount).collect())
    }

    /// Объём из строки с этим именем.
    fn bytes(&self, name: &str) -> Option<u64> {
        self.0.get(name).copied()
    }

    /// Память сервера. `None`, если общего объёма ядро не назвало.
    pub(crate) fn memory(&self) -> Option<MemoryStats> {
        let total_bytes = self.bytes("MemTotal").filter(|total| *total > 0)?;
        let free_bytes = self
            .bytes("MemAvailable")
            .filter(|available| *available > 0)
            .unwrap_or_else(|| self.estimated_available().min(total_bytes));
        let used_bytes = total_bytes.saturating_sub(free_bytes);
        Some(MemoryStats {
            used_bytes,
            free_bytes,
            total_bytes,
            percent: share(used_bytes, total_bytes),
        })
    }

    /// Доступная память на ядрах до 3.14, где строки `MemAvailable` нет: свободная
    /// и та, которую ядро отдаст по первой просьбе. Общая память посчитана ядром
    /// внутри кеша, но отдать её оно не может.
    fn estimated_available(&self) -> u64 {
        ["MemFree", "Buffers", "Cached", "SReclaimable"]
            .into_iter()
            .filter_map(|name| self.bytes(name))
            .fold(0, u64::saturating_add)
            .saturating_sub(self.bytes("Shmem").unwrap_or_default())
    }

    /// Подкачка. `None` — сведений о ней нет; нулевой объём — подкачки нет.
    pub(crate) fn swap(&self) -> Option<SwapStats> {
        let total_bytes = self.bytes("SwapTotal")?;
        let used_bytes = total_bytes.saturating_sub(self.bytes("SwapFree").unwrap_or_default());
        Some(SwapStats {
            used_bytes,
            total_bytes,
            percent: share(used_bytes, total_bytes),
        })
    }
}

/// Доля в процентах; ноль, если делить не на что.
fn share(part: u64, whole: u64) -> f64 {
    match whole {
        0 => 0.0,
        _ => part as f64 / whole as f64 * 100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Память из текста `/proc/meminfo`.
    fn parse_memory(text: &str) -> Option<MemoryStats> {
        MemoryTable::read(&text.lines().collect::<Vec<_>>()).memory()
    }

    /// Подкачка из текста `/proc/meminfo`.
    fn parse_swap(text: &str) -> Option<SwapStats> {
        MemoryTable::read(&text.lines().collect::<Vec<_>>()).swap()
    }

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
