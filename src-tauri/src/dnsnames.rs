//! Which site an address belongs to, from Windows' own DNS cache (what `ipconfig /displaydns` lists): the names this PC
//! has looked up lately. Nothing is asked over the network. A program that does its own lookups (most browsers with
//! "secure DNS") leaves no name here; its connections stay plain addresses.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One cached lookup: the name asked for, the names it was passed on to (CNAME), the addresses it ended at.
#[derive(Clone, Debug, Default, PartialEq)]
struct Lookup {
    name: String,
    passed_on: Vec<String>,
    addresses: Vec<IpAddr>,
}

/// Names a connection keeps after they left Windows' cache (it forgets most within minutes); far more than anybody has.
const MOST: usize = 5000;
const NAMES_EACH: usize = 4;
const AGAIN_AFTER: Duration = Duration::from_secs(6);

#[derive(Default)]
struct Known {
    names: HashMap<IpAddr, Vec<String>>,
    read: Option<Instant>,
}
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

/// Adds what was read to what is known: a name somebody asked for comes before a hoster's own name
/// ("www.example.com" before "e1234.cdn.net"), newer ones before older ones.
fn learn(known: &mut HashMap<IpAddr, Vec<String>>, lookups: Vec<Lookup>) {
    let hosters: HashSet<String> = lookups.iter().flat_map(|l| l.passed_on.iter().cloned()).collect();
    let mut fresh: HashMap<IpAddr, Vec<String>> = HashMap::new();
    for l in lookups {
        for ip in l.addresses.into_iter().filter(|ip| !ip.is_loopback() && !ip.is_unspecified()) {
            let list = fresh.entry(ip).or_default();
            if !list.contains(&l.name) {
                list.push(l.name.clone());
            }
        }
    }
    if known.len() + fresh.len() > MOST {
        known.clear();
    }
    for (ip, mut list) in fresh {
        list.sort_by_key(|n| (hosters.contains(n), n.len()));
        for old in known.remove(&ip).unwrap_or_default() {
            if !list.contains(&old) {
                list.push(old);
            }
        }
        list.truncate(NAMES_EACH);
        known.insert(ip, list);
    }
}

/// The names of these addresses, the likeliest first; addresses without one are left out.
pub fn of(ips: impl Iterator<Item = IpAddr>) -> HashMap<IpAddr, Vec<String>> {
    let mut lock = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = lock.get_or_insert_with(Known::default);
    if known.read.is_none_or(|t| t.elapsed() > AGAIN_AFTER) {
        learn(&mut known.names, lookups());
        known.read = Some(Instant::now());
    }
    ips.filter_map(|ip| Some((ip, known.names.get(&ip)?.clone()))).collect()
}

#[cfg(windows)]
fn lookups() -> Vec<Lookup> {
    use windows::core::{s, w, PCWSTR, PWSTR};
    use windows::Win32::NetworkManagement::Dns::{
        DnsFree, DnsFreeFlat, DnsFreeRecordList, DnsQuery_W, DNS_QUERY_NO_WIRE_QUERY, DNS_QUERY_OPTIONS, DNS_RECORDA,
        DNS_TYPE,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    const A: u16 = 1;
    const CNAME: u16 = 5;
    const AAAA: u16 = 28;
    // the cache alone answers, nothing leaves the PC; without the second bit (ipconfig sets it too) most entries of the
    // table come back as "not found"
    const FROM_CACHE: DNS_QUERY_OPTIONS = DNS_QUERY_OPTIONS(DNS_QUERY_NO_WIRE_QUERY.0 | 0x8000);

    #[repr(C)]
    struct Entry {
        next: *mut Entry,
        name: PWSTR,
        kind: u16,
        length: u16,
        flags: u32,
    }
    type GetTable = unsafe extern "system" fn(*mut *mut Entry) -> i32;

    let mut names: Vec<(String, u16)> = Vec::new();
    unsafe {
        let Ok(dll) = LoadLibraryExW(w!("dnsapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return Vec::new() };
        // not in the documented headers, but what ipconfig itself uses; without it there are simply no names
        let Some(f) = GetProcAddress(dll, s!("DnsGetCacheDataTable")) else { return Vec::new() };
        let table = std::mem::transmute::<unsafe extern "system" fn() -> isize, GetTable>(f);
        let mut first: *mut Entry = std::ptr::null_mut();
        if table(&mut first) == 0 {
            return Vec::new();
        }
        let mut at = first;
        while !at.is_null() {
            let e = at.read();
            if !e.name.is_null() {
                if let (Ok(name), true) = (e.name.to_string(), [A, AAAA, CNAME].contains(&e.kind)) {
                    names.push((name, e.kind));
                }
                DnsFree(Some(e.name.0 as *const _), DnsFreeFlat);
            }
            DnsFree(Some(at as *const _), DnsFreeFlat);
            at = e.next;
        }
    }
    let mut asked: HashSet<(String, u16)> = HashSet::new();
    let mut out = Vec::new();
    for (name, kind) in names.into_iter().take(MOST) {
        for want in if kind == CNAME { vec![A, AAAA] } else { vec![kind] } {
            if !asked.insert((name.to_lowercase(), want)) {
                continue;
            }
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let mut list: *mut DNS_RECORDA = std::ptr::null_mut();
            let done = unsafe { DnsQuery_W(PCWSTR(wide.as_ptr()), DNS_TYPE(want), FROM_CACHE, None, &mut list, None) };
            if done.is_err() || list.is_null() {
                continue;
            }
            let mut l = Lookup { name: name.to_lowercase(), ..Default::default() };
            let mut at = list;
            while !at.is_null() {
                let r = unsafe { &*at };
                // the wide form of the call gives wide names, whatever the pointer's type says
                let owner = match r.pName.is_null() {
                    true => String::new(),
                    false => unsafe { PCWSTR(r.pName.0 as *const u16).to_string() }.unwrap_or_default().to_lowercase(),
                };
                match r.wType {
                    A => l.addresses.push(IpAddr::from(unsafe { r.Data.A.IpAddress }.to_ne_bytes())),
                    AAAA => l.addresses.push(IpAddr::from(unsafe { r.Data.AAAA.Ip6Address.IP6Byte })),
                    _ => {}
                }
                if !owner.is_empty() && owner != l.name && !l.passed_on.contains(&owner) {
                    l.passed_on.push(owner);
                }
                at = r.pNext;
            }
            unsafe { DnsFree(Some(list as *const _), DnsFreeRecordList) };
            out.push(l);
        }
    }
    out
}

#[cfg(not(windows))]
fn lookups() -> Vec<Lookup> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    fn lookup(name: &str, passed_on: &[&str], addresses: &[&str]) -> Lookup {
        Lookup { name: name.into(), passed_on: passed_on.iter().map(|s| s.to_string()).collect(), addresses: addresses.iter().map(|a| ip(a)).collect() }
    }

    #[test]
    fn the_name_that_was_asked_for_comes_before_the_hosters() {
        let mut known = HashMap::new();
        learn(
            &mut known,
            vec![
                lookup("e12.cdn.net", &[], &["9.9.9.1"]),
                lookup("www.example.com", &["e12.cdn.net"], &["9.9.9.1", "2001:db8::1"]),
                lookup("localhost", &[], &["127.0.0.1"]),
            ],
        );
        assert_eq!(known[&ip("9.9.9.1")], ["www.example.com", "e12.cdn.net"]);
        assert_eq!(known[&ip("2001:db8::1")], ["www.example.com"]);
        assert!(!known.contains_key(&ip("127.0.0.1")));
    }

    #[test]
    fn a_name_stays_known_after_windows_forgot_it_and_the_newest_leads() {
        let mut known = HashMap::new();
        learn(&mut known, vec![lookup("old.example", &[], &["9.9.9.1"])]);
        learn(&mut known, vec![]);
        assert_eq!(known[&ip("9.9.9.1")], ["old.example"]);
        learn(&mut known, vec![lookup("a-much-longer-new.example", &[], &["9.9.9.1"])]);
        assert_eq!(known[&ip("9.9.9.1")], ["a-much-longer-new.example", "old.example"]);
        for i in 0..10 {
            learn(&mut known, vec![lookup(&format!("n{i}.example"), &[], &["9.9.9.1"])]);
        }
        assert_eq!(known[&ip("9.9.9.1")].len(), NAMES_EACH);
        assert_eq!(known[&ip("9.9.9.1")][0], "n9.example");
    }

    #[test]
    #[cfg(windows)]
    fn reading_windows_own_cache_is_quick_and_repeatable() {
        let t = Instant::now();
        let first = lookups();
        let took = t.elapsed();
        let named = first.iter().filter(|l| !l.addresses.is_empty()).count();
        println!("{} lookups, {named} with addresses, {} ms", first.len(), took.as_millis());
        // many times over: a wrong free would crash here
        for _ in 0..20 {
            lookups();
        }
        assert!(took < Duration::from_secs(5));
        assert!(first.iter().all(|l| !l.name.is_empty()));
    }
}
