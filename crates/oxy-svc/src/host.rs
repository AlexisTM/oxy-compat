// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Host facts from procfs, sysfs, uname and getifaddrs.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CStr;
use std::path::Path;

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// One logical CPU from /proc/cpuinfo.
#[derive(Debug, Clone, Default)]
pub struct Cpu {
    pub index: u32,
    pub model: String,
    pub mhz: u32,
    pub physical: u32,
    pub core: u32,
    pub flags: BTreeSet<String>,
}

pub fn cpus() -> Vec<Cpu> {
    let mut out = Vec::new();
    let mut cur = Cpu::default();
    let mut any = false;
    for line in read("/proc/cpuinfo").lines() {
        let Some((k, v)) = line.split_once(':') else {
            if any {
                out.push(std::mem::take(&mut cur));
                any = false;
            }
            continue;
        };
        any = true;
        let (k, v) = (k.trim(), v.trim());
        match k {
            "processor" => cur.index = v.parse().unwrap_or(0),
            "model name" | "Processor" => cur.model = v.to_string(),
            "cpu MHz" => cur.mhz = v.parse::<f64>().map(|f| f as u32).unwrap_or(0),
            "physical id" => cur.physical = v.parse().unwrap_or(0),
            "core id" => cur.core = v.parse().unwrap_or(0),
            "flags" | "Features" => cur.flags = v.split_whitespace().map(str::to_string).collect(),
            _ => {}
        }
    }
    if any {
        out.push(cur);
    }
    out
}

fn sysconf(name: libc::c_int) -> u32 {
    // SAFETY: sysconf has no memory-safety preconditions.
    let n = unsafe { libc::sysconf(name) };
    if n < 0 { 0 } else { n as u32 }
}

pub fn processor_count() -> u32 {
    sysconf(libc::_SC_NPROCESSORS_CONF).max(1)
}

pub fn processor_online_count() -> u32 {
    sysconf(libc::_SC_NPROCESSORS_ONLN).max(1)
}

pub fn core_count(online_only: bool) -> u32 {
    let online: BTreeSet<u32> = parse_cpu_list(&read("/sys/devices/system/cpu/online")).into_iter().collect();
    let cores: BTreeSet<(u32, u32)> =
        cpus().iter().filter(|c| !online_only || online.is_empty() || online.contains(&c.index)).map(|c| (c.physical, c.core)).collect();
    (cores.len() as u32).max(1)
}

fn parse_cpu_list(s: &str) -> Vec<u32> {
    let mut v = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) {
                    v.extend(a..=b);
                }
            }
            None => {
                if let Ok(a) = part.parse() {
                    v.push(a);
                }
            }
        }
    }
    v
}

/// Maximum frequency in MHz, from cpufreq when available.
pub fn processor_speed(cpu: u32) -> u32 {
    let f = read(format!("/sys/devices/system/cpu/cpu{cpu}/cpufreq/cpuinfo_max_freq"));
    if let Ok(khz) = f.trim().parse::<u32>() {
        return khz / 1000;
    }
    cpus().into_iter().find(|c| c.index == cpu).map_or(0, |c| c.mhz)
}

pub fn processor_description(cpu: u32) -> String {
    cpus().into_iter().find(|c| c.index == cpu).map(|c| c.model).unwrap_or_default()
}

pub fn has_flag(f: &str) -> bool {
    cpus().first().is_some_and(|c| c.flags.contains(f))
}

fn module_param(path: &str) -> bool {
    matches!(read(path).trim(), "Y" | "y" | "1")
}

pub fn hw_virt() -> bool {
    has_flag("vmx") || has_flag("svm")
}

pub fn nested_paging() -> bool {
    has_flag("ept") || has_flag("npt")
}

pub fn unrestricted_guest() -> bool {
    has_flag("svm") || (has_flag("vmx") && (module_param("/sys/module/kvm_intel/parameters/unrestricted_guest") || has_flag("unrestricted_guest")))
}

pub fn nested_hw_virt() -> bool {
    module_param("/sys/module/kvm_intel/parameters/nested") || module_param("/sys/module/kvm_amd/parameters/nested")
}

pub fn kvm_available() -> bool {
    Path::new("/dev/kvm").exists()
}

/// (total, available) in MB.
pub fn memory_mb() -> (u32, u32) {
    let mut total = 0u64;
    let mut avail = 0u64;
    for line in read("/proc/meminfo").lines() {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
        let kb: u64 = v.parse().unwrap_or(0);
        match k {
            "MemTotal:" => total = kb,
            "MemAvailable:" => avail = kb,
            _ => {}
        }
    }
    ((total / 1024) as u32, (avail / 1024) as u32)
}

pub struct Uname {
    pub sysname: String,
    pub release: String,
    pub version: String,
}

pub fn uname() -> Uname {
    // SAFETY: utsname is plain data; uname fills it and returns 0 on success.
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    // SAFETY: u is a valid, writable utsname.
    if unsafe { libc::uname(&mut u) } != 0 {
        return Uname { sysname: "Linux".into(), release: String::new(), version: String::new() };
    }
    let s = |a: &[libc::c_char]| {
        // SAFETY: uname NUL-terminates every field within its array.
        unsafe { CStr::from_ptr(a.as_ptr()) }.to_string_lossy().into_owned()
    };
    Uname { sysname: s(&u.sysname), release: s(&u.release), version: s(&u.version) }
}

/// `/etc/resolv.conf`: (name servers, domain, search list).
pub fn dns() -> (Vec<String>, Vec<String>, String, Vec<String>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut domain = String::new();
    let mut search = Vec::new();
    for line in read("/etc/resolv.conf").lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("nameserver") => {
                if let Some(a) = it.next() {
                    if a.contains(':') { v6.push(a.to_string()) } else { v4.push(a.to_string()) }
                }
            }
            Some("domain") => domain = it.next().unwrap_or_default().to_string(),
            Some("search") => search = it.map(str::to_string).collect(),
            _ => {}
        }
    }
    if domain.is_empty()
        && let Some(s) = search.first()
    {
        domain = s.clone();
    }
    (v4, v6, domain, search)
}

#[derive(Debug, Clone, Default)]
pub struct NetIf {
    pub name: String,
    pub mac: String,
    pub up: bool,
    pub ethernet: bool,
    pub wireless: bool,
    pub ipv4: String,
    pub mask4: String,
    pub ipv6: String,
    pub prefix6: u32,
    pub loopback: bool,
}

fn sockaddr_ip(sa: *const libc::sockaddr) -> Option<(std::net::IpAddr, bool)> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: getifaddrs entries point to sockaddr of the family they declare.
    unsafe {
        match i32::from((*sa).sa_family) {
            libc::AF_INET => {
                let s = &*(sa as *const libc::sockaddr_in);
                Some((std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr))), false))
            }
            libc::AF_INET6 => {
                let s = &*(sa as *const libc::sockaddr_in6);
                Some((std::net::IpAddr::V6(std::net::Ipv6Addr::from(s.sin6_addr.s6_addr)), true))
            }
            _ => None,
        }
    }
}

pub fn interfaces() -> Vec<NetIf> {
    let mut map: BTreeMap<String, NetIf> = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir("/sys/class/net") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let dir = e.path();
            let kind: u32 = read(dir.join("type")).trim().parse().unwrap_or(0);
            let flags = u32::from_str_radix(read(dir.join("flags")).trim().trim_start_matches("0x"), 16).unwrap_or(0);
            map.insert(
                name.clone(),
                NetIf {
                    mac: read(dir.join("address")).trim().to_string(),
                    up: read(dir.join("operstate")).trim() == "up" || (flags & libc::IFF_UP as u32 != 0 && kind == 772),
                    ethernet: kind == 1,
                    loopback: kind == 772,
                    wireless: dir.join("wireless").exists() || dir.join("phy80211").exists(),
                    name,
                    ..NetIf::default()
                },
            );
        }
    }
    let mut ifa: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs allocates a list we walk and free with freeifaddrs.
    if unsafe { libc::getifaddrs(&mut ifa) } == 0 {
        let mut cur = ifa;
        while !cur.is_null() {
            // SAFETY: cur is a node of the list returned by getifaddrs.
            let e = unsafe { &*cur };
            // SAFETY: ifa_name is a NUL-terminated string owned by the list.
            let name = unsafe { CStr::from_ptr(e.ifa_name) }.to_string_lossy().into_owned();
            if let (Some(n), Some((ip, v6))) = (map.get_mut(&name), sockaddr_ip(e.ifa_addr)) {
                let mask = sockaddr_ip(e.ifa_netmask).map(|m| m.0);
                if v6 {
                    if n.ipv6.is_empty() {
                        n.ipv6 = ip.to_string();
                        if let Some(std::net::IpAddr::V6(m)) = mask {
                            n.prefix6 = u128::from(m).count_ones();
                        }
                    }
                } else if n.ipv4.is_empty() {
                    n.ipv4 = ip.to_string();
                    n.mask4 = mask.map(|m| m.to_string()).unwrap_or_default();
                }
            }
            cur = e.ifa_next;
        }
        // SAFETY: ifa came from getifaddrs and is freed once.
        unsafe { libc::freeifaddrs(ifa) };
    }
    map.into_values().collect()
}

/// Optical and floppy drives: `/dev/sr*`, `/dev/fd*`.
pub fn drives(prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/dev")
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(prefix) && n[prefix.len()..].chars().all(|c| c.is_ascii_digit()) && n.len() > prefix.len())
                .map(|n| format!("/dev/{n}"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn facts() {
        assert!(super::processor_count() >= 1);
        assert!(super::memory_mb().0 > 0);
        assert!(!super::uname().release.is_empty());
        assert!(super::interfaces().iter().any(|i| i.loopback));
        assert_eq!(super::parse_cpu_list("0-3,6"), vec![0, 1, 2, 3, 6]);
    }
}
