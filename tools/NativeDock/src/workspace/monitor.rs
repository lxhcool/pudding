use std::{collections::HashMap, time::Instant};
use windows::Win32::{
    Foundation::FILETIME,
    NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2},
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

#[derive(Default, Clone, PartialEq)]
pub(crate) struct Sample {
    pub cpu: Option<u8>,
    pub memory: Option<u8>,
    pub network: [String; 2],
}

#[derive(Default)]
pub struct Counters {
    previous: Option<(u64, u64)>,
    traffic: HashMap<u32, (u64, u64)>,
    last: Option<Instant>,
}

fn rate(b: f64) -> String {
    if b >= 1048576. {
        format!("{:.1} MB/s", b / 1048576.)
    } else if b >= 1024. {
        format!("{:.0} KB/s", b / 1024.)
    } else {
        format!("{b:.0} B/s")
    }
}
fn delta(now: (u64, u64), last: Option<&(u64, u64)>) -> (u64, u64) {
    last.map_or((0, 0), |v| {
        (now.0.saturating_sub(v.0), now.1.saturating_sub(v.1))
    })
}
impl Counters {
    pub fn sample(&mut self) -> Sample {
        let now = Instant::now();
        let seconds = self
            .last
            .replace(now)
            .map_or(1., |t| now.duration_since(t).as_secs_f64())
            .max(0.01);
        let mut stats = Sample::default();
        unsafe {
            let (mut i, mut k, mut u) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            let ticks = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) + v.dwLowDateTime as u64;
            if GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).is_ok() {
                let sample = (ticks(k) + ticks(u), ticks(i));
                let (total, idle) = delta(sample, self.previous.as_ref());
                if total > 0 {
                    stats.cpu = Some(
                        (100. * total.saturating_sub(idle) as f64 / total as f64).round() as u8,
                    );
                }
                self.previous = Some(sample);
            }
            let mut m = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                stats.memory = Some(m.dwMemoryLoad.min(100) as u8);
            }
            let mut table = std::ptr::null_mut();
            if GetIfTable2(&mut table).is_ok() && !table.is_null() {
                let mut next = HashMap::new();
                let (mut up, mut down) = (0u64, 0u64);
                for row in std::slice::from_raw_parts(
                    (*table).Table.as_ptr(),
                    (*table).NumEntries as usize,
                ) {
                    if row.OperStatus.0 != 1 || row.Type == 24 || row.Type == 131 {
                        continue;
                    }
                    let bytes = (row.OutOctets, row.InOctets);
                    let (o, i) = delta(bytes, self.traffic.get(&row.InterfaceIndex));
                    up += o;
                    down += i;
                    next.insert(row.InterfaceIndex, bytes);
                }
                FreeMibTable(table.cast());
                self.traffic = next;
                stats.network = [rate(up as f64 / seconds), rate(down as f64 / seconds)];
            } else {
                self.traffic.clear();
            }
        }
        stats
    }
}

pub fn gpu() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let binary =
        std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/nvidia-smi.exe");
    if !binary.is_file() {
        return None;
    }
    let output = std::process::Command::new(binary)
        .args([
            "--query-gpu=temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    let t = std::str::from_utf8(&output.stdout)
        .ok()?
        .lines()
        .next()?
        .trim()
        .parse::<u8>()
        .ok()?;
    Some(format!("GPU {t} °C"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rates_ignore_initial_samples_and_adapter_resets() {
        assert_eq!(delta((100, 200), None), (0, 0));
        assert_eq!(delta((10, 240), Some(&(100, 200))), (0, 40));
        assert_eq!(rate(1048576.), "1.0 MB/s");
    }
}
