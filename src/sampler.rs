//! Reading the current numbers from Windows.

use crate::{
    config::Connection,
    format::Reading,
    net::{self, Adapter, Meter},
    win::{from_wide, wide},
};
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    NetworkManagement::{
        IpHelper::{FreeMibTable, GetBestInterface, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2},
        Ndis::IfOperStatusUp,
    },
    System::{
        Performance::*,
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

const LOOPBACK: u32 = 24;
const HARDWARE_FLAG: u8 = 1;
const FILTER_FLAG: u8 = 2;

/// Every network adapter, without the duplicates Windows lists for filters.
pub fn adapters() -> Vec<Adapter> {
    let mut table: *mut MIB_IF_TABLE2 = null_mut();
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return Vec::new();
        }
        let first: *const MIB_IF_ROW2 = (&raw const (*table).Table).cast();
        let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize);
        let list = rows
            .iter()
            .filter(|r| {
                r.Type != LOOPBACK && r.InterfaceAndOperStatusFlags._bitfield & FILTER_FLAG == 0
            })
            .map(|r| Adapter {
                id: r.InterfaceLuid.Value,
                index: r.InterfaceIndex,
                description: from_wide(&r.Description),
                hardware: r.InterfaceAndOperStatusFlags._bitfield & HARDWARE_FLAG != 0,
                up: r.OperStatus == IfOperStatusUp,
                received: r.InOctets,
                sent: r.OutOctets,
            })
            .collect();
        FreeMibTable(table.cast());
        list
    }
}

/// Index of the adapter that carries internet traffic. This only looks at the
/// routing table; nothing is sent.
fn internet_route() -> Option<u32> {
    let mut index = 0;
    let address = u32::from_ne_bytes([1, 1, 1, 1]);
    (unsafe { GetBestInterface(address, &mut index) } == 0).then_some(index)
}

/// Percentage in use, bytes used and bytes installed.
fn memory() -> Option<(u8, u64, u64)> {
    unsafe {
        let mut status: MEMORYSTATUSEX = zeroed();
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then(|| {
            (
                status.dwMemoryLoad.min(100) as u8,
                status.ullTotalPhys - status.ullAvailPhys,
                status.ullTotalPhys,
            )
        })
    }
}

/// CPU use from the counter Task Manager shows, or from the system's idle time
/// if performance counters are unavailable.
struct Cpu {
    query: isize,
    counter: isize,
    times: Option<(u64, u64)>,
}

impl Cpu {
    fn new() -> Cpu {
        let (mut query, mut counter) = (0, 0);
        let path = wide(r"\Processor Information(_Total)\% Processor Utility");
        unsafe {
            if PdhOpenQueryW(null(), 0, &mut query) != 0 {
                query = 0;
            } else if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0
                || PdhCollectQueryData(query) != 0
            {
                PdhCloseQuery(query);
                query = 0;
            }
        }
        Cpu {
            query,
            counter,
            times: system_times(),
        }
    }

    fn read(&mut self) -> Option<u8> {
        let now = system_times();
        let previous = std::mem::replace(&mut self.times, now);
        self.read_counter()
            .or_else(|| busy_percent(previous?, now?))
    }

    fn read_counter(&self) -> Option<u8> {
        if self.query == 0 {
            return None;
        }
        unsafe {
            let mut value: PDH_FMT_COUNTERVALUE = zeroed();
            if PdhCollectQueryData(self.query) != 0
                || PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, null_mut(), &mut value)
                    != 0
                || value.CStatus > PDH_CSTATUS_NEW_DATA
            {
                return None;
            }
            // Turbo speeds push this counter above 100.
            Some(value.Anonymous.doubleValue.clamp(0.0, 100.0) as u8)
        }
    }
}

impl Drop for Cpu {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

/// Idle time and total time, summed over all processors.
fn system_times() -> Option<(u64, u64)> {
    fn ticks(t: FILETIME) -> u64 {
        u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
    }
    unsafe {
        let (mut idle, mut kernel, mut user) = zeroed();
        // Kernel time includes idle time.
        (GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0)
            .then(|| (ticks(idle), ticks(kernel) + ticks(user)))
    }
}

fn busy_percent(before: (u64, u64), after: (u64, u64)) -> Option<u8> {
    let idle = after.0.checked_sub(before.0)?;
    let total = after.1.checked_sub(before.1)?;
    if total == 0 {
        return None;
    }
    Some((total.saturating_sub(idle) * 100 / total) as u8)
}

pub struct Sampler {
    cpu: Cpu,
    meter: Meter,
    last: Instant,
}

impl Default for Sampler {
    fn default() -> Self {
        Sampler::new()
    }
}

impl Sampler {
    pub fn new() -> Sampler {
        Sampler {
            cpu: Cpu::new(),
            meter: Meter::default(),
            last: Instant::now(),
        }
    }

    /// Takes a reading and also returns the names of the usable adapters.
    pub fn read(&mut self, connection: &Connection) -> (Reading, Vec<String>) {
        let adapters = adapters();
        let now = Instant::now();
        let chosen = net::select(&adapters, connection, internet_route());
        let speed = self.meter.update(&chosen, now - self.last);
        self.last = now;
        let names: Vec<&str> = chosen.iter().map(|a| a.description.as_str()).collect();
        let memory = memory();
        let reading = Reading {
            upload: speed.up,
            download: speed.down,
            cpu: self.cpu.read(),
            memory: memory.map(|m| m.0),
            memory_used: memory.map_or(0, |m| m.1),
            memory_total: memory.map_or(0, |m| m.2),
            adapter: names.join("\r\n"),
        };
        let mut usable: Vec<String> = adapters
            .into_iter()
            // Windows' internal dial-up parts are always "up" but never useful.
            .filter(|a| a.up && !a.description.starts_with("WAN Miniport"))
            .map(|a| a.description)
            .collect();
        usable.sort();
        usable.dedup();
        (reading, usable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_percent_from_times() {
        assert_eq!(busy_percent((0, 0), (75, 100)), Some(25));
        assert_eq!(busy_percent((0, 0), (110, 100)), Some(0));
        assert_eq!(busy_percent((5, 5), (5, 5)), None);
        assert_eq!(busy_percent((50, 100), (0, 200)), None);
    }

    #[test]
    fn this_pc_gives_sensible_readings() {
        let mut sampler = Sampler::new();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (r, _) = sampler.read(&Connection::Auto);
        assert!((1..=100).contains(&r.memory.unwrap()));
        assert!(r.memory_used > 0 && r.memory_used < r.memory_total);
        assert!(r.cpu.unwrap() <= 100);
        assert_eq!((r.upload, r.download), (0, 0), "first reading has no speed");
    }
}
