//! Why the CPU runs below its full speed right now: only from what is measured, never guessed.
//!
//! * `smu`: the limiters of an AMD Ryzen's firmware (its SMU "PM table"): PPT (package power), TDC (sustained
//!   current), EDC (peak current) and the thermal limit, each with its value and its limit, as Ryzen Master shows
//!   them. Reading the table takes a kernel driver, so it comes from a tool that has one: PulseTray's Sensor Support
//!   (LibreHardwareMonitor, lhm.rs; versions whose table layout for the CPU names the limits) or a running HWiNFO
//!   (extsensors.rs, its "CPU PPT Limit" / "CPU TDC Limit" / "CPU EDC Limit" / "Thermal Limit" shares).
//! * `msr`: the CPU's own throttle status bits as HWiNFO reads them (Intel's "Power Limit Exceeded" / "Thermal
//!   Throttling" and the like; AMD's HTC / PROCHOT).
//! * `os`: Windows reports a limit ("% Performance Limit" under 100, pdh.rs). Only that there is one is passed on:
//!   Microsoft documents no meaning for the bits of "Performance Limit Flags" (`cpu.limit` keeps them raw).
//!
//! Nothing measured: no reason at all (`None`), never an estimate.

use serde::Serialize;

/// One limiter: its value, its limit and how much of the limit is used (%). A tool may give only the share.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub value: Option<f32>,
    pub limit: Option<f32>,
    pub pct: f32,
}

impl Pair {
    /// A value and its limit (W, A or °C), both read.
    pub fn of(value: Option<f32>, limit: Option<f32>) -> Option<Self> {
        let (v, l) = (value?, limit?);
        (v.is_finite() && l.is_finite() && v >= 0.0 && l > 0.0 && l < 10_000.0)
            .then(|| Pair { value: Some(v), limit: Some(l), pct: v / l * 100.0 })
    }

    /// A share of the limit (%) as a tool reports it, with the value where it is read too (the limit follows).
    pub fn share(pct: Option<f32>, value: Option<f32>) -> Option<Self> {
        let pct = pct.filter(|p| p.is_finite() && (0.0..=1000.0).contains(p))?;
        let value = value.filter(|v| v.is_finite() && *v >= 0.0);
        let limit = value.filter(|_| pct >= 1.0).map(|v| v * 100.0 / pct);
        Some(Pair { value, limit, pct })
    }
}

/// What a tool measured of the CPU's limiters.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Limiters {
    /// Package power (W).
    pub ppt: Option<Pair>,
    /// Sustained (thermal design) current (A).
    pub tdc: Option<Pair>,
    /// Peak (electrical design) current (A).
    pub edc: Option<Pair>,
    /// Temperature (°C) against the thermal limit.
    pub thm: Option<Pair>,
    /// Throttle status bits (Yes / No readings).
    pub power_flag: bool,
    pub thermal_flag: bool,
    pub current_flag: bool,
    /// "smu" (limiters with values) or "msr" (status bits only).
    pub source: &'static str,
    /// Which tool read it: "lhm" (Sensor Support) or "hwinfo".
    pub origin: &'static str,
}

impl Limiters {
    pub fn has_pairs(&self) -> bool {
        self.ppt.is_some() || self.tdc.is_some() || self.edc.is_some() || self.thm.is_some()
    }

    pub fn has_flags(&self) -> bool {
        self.power_flag || self.thermal_flag || self.current_flag
    }
}

/// A power or current limiter counts as reached from this share of its limit on: the firmware holds the value right
/// at the limit (87.6 of 88 W = 99.5 %), and a tool's reading is an average over its interval.
pub const AT_LIMIT_PCT: f32 = 97.0;
/// The thermal limiter counts as reached within this many degrees of the limit (or at 99 % of it as a share).
pub const THM_MARGIN_C: f32 = 1.0;
const THM_AT_PCT: f32 = 99.0;

fn at_limit(p: Option<Pair>) -> bool {
    p.is_some_and(|p| p.pct >= AT_LIMIT_PCT)
}

fn thermal_at_limit(p: Option<Pair>) -> bool {
    p.is_some_and(|p| match (p.value, p.limit) {
        (Some(v), Some(l)) => v >= l - THM_MARGIN_C,
        _ => p.pct >= THM_AT_PCT,
    })
}

/// The reasons the measured limiters give: "power", "current", "thermal" (in that order); empty = none is reached.
pub fn reasons_of(l: &Limiters) -> Vec<&'static str> {
    let mut out = Vec::new();
    if at_limit(l.ppt) || l.power_flag {
        out.push("power");
    }
    if at_limit(l.tdc) || at_limit(l.edc) || l.current_flag {
        out.push("current");
    }
    if thermal_at_limit(l.thm) || l.thermal_flag {
        out.push("thermal");
    }
    out
}

/// Two tools' readings as one: Sensor Support first (PulseTray's own set-up), then what HWiNFO adds.
pub fn merge(lhm: Option<Limiters>, hwinfo: Option<Limiters>) -> Option<Limiters> {
    match (lhm, hwinfo) {
        (Some(a), Some(b)) => Some(Limiters {
            ppt: a.ppt.or(b.ppt),
            tdc: a.tdc.or(b.tdc),
            edc: a.edc.or(b.edc),
            thm: a.thm.or(b.thm),
            power_flag: a.power_flag || b.power_flag,
            thermal_flag: a.thermal_flag || b.thermal_flag,
            current_flag: a.current_flag || b.current_flag,
            source: if a.has_pairs() || b.has_pairs() { "smu" } else { "msr" },
            origin: if a.has_pairs() || !b.has_pairs() { a.origin } else { b.origin },
        }),
        (a, b) => a.or(b),
    }
}

/// The CPU's limit reasons and where they come from.
///
/// * A tool measured the limiters: their reasons (empty when none is reached), plus "os" when Windows limits too.
/// * Only Windows' counters, and they report a limit: `["os"]` from "os".
/// * Otherwise nothing is measured: `(None, None)`. Windows' counters showing no limit are no answer on their own:
///   a Ryzen at its power cap reads 100 % there.
pub fn decide(measured: Option<&Limiters>, os_limited: Option<bool>) -> (Option<Vec<&'static str>>, Option<&'static str>) {
    let os = os_limited == Some(true);
    match measured.filter(|l| l.has_pairs() || l.has_flags() || l.source == "msr") {
        Some(l) => {
            let mut r = reasons_of(l);
            if os {
                r.push("os");
            }
            (Some(r), Some(l.source))
        }
        None if os => (Some(vec!["os"]), Some("os")),
        None => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smu(ppt: (f32, f32), tdc: (f32, f32), edc: (f32, f32), thm: (f32, f32)) -> Limiters {
        Limiters {
            ppt: Pair::of(Some(ppt.0), Some(ppt.1)),
            tdc: Pair::of(Some(tdc.0), Some(tdc.1)),
            edc: Pair::of(Some(edc.0), Some(edc.1)),
            thm: Pair::of(Some(thm.0), Some(thm.1)),
            source: "smu",
            origin: "lhm",
            ..Limiters::default()
        }
    }

    #[test]
    fn a_ryzen_at_its_ppt_is_power_limited() {
        // what Ryzen Master shows for a 9600X under full load: PPT 87.6 / 88 W, TDC 61 / 75 A, EDC 90 / 150 A, 64 / 95 °C
        let l = smu((87.6, 88.0), (61.0, 75.0), (90.0, 150.0), (64.0, 95.0));
        assert_eq!(reasons_of(&l), ["power"]);
        assert_eq!(decide(Some(&l), Some(false)), (Some(vec!["power"]), Some("smu")));
        assert!((l.ppt.unwrap().pct - 99.545).abs() < 0.01);
    }

    #[test]
    fn current_and_heat_are_their_own_reasons() {
        assert_eq!(reasons_of(&smu((70.0, 88.0), (74.0, 75.0), (90.0, 150.0), (60.0, 95.0))), ["current"], "TDC at 98.7 %");
        assert_eq!(reasons_of(&smu((70.0, 88.0), (40.0, 75.0), (150.0, 150.0), (60.0, 95.0))), ["current"], "EDC at its limit");
        assert_eq!(reasons_of(&smu((70.0, 88.0), (40.0, 75.0), (90.0, 150.0), (94.0, 95.0))), ["thermal"], "within 1 °C");
        assert_eq!(reasons_of(&smu((70.0, 88.0), (40.0, 75.0), (90.0, 150.0), (93.9, 95.0))), Vec::<&str>::new());
        assert_eq!(reasons_of(&smu((141.0, 142.0), (95.0, 95.0), (100.0, 140.0), (90.0, 90.0))), ["power", "current", "thermal"]);
    }

    #[test]
    fn nothing_reached_is_an_empty_measured_answer() {
        let l = smu((40.0, 88.0), (30.0, 75.0), (60.0, 150.0), (55.0, 95.0));
        assert_eq!(decide(Some(&l), Some(false)), (Some(vec![]), Some("smu")));
        assert_eq!(decide(Some(&l), None), (Some(vec![]), Some("smu")), "Windows' counters not read (popup closed)");
        assert_eq!(decide(Some(&l), Some(true)), (Some(vec!["os"]), Some("smu")), "Windows limits as well");
        assert_eq!(reasons_of(&smu((85.3, 88.0), (0.0, 75.0), (0.0, 150.0), (0.0, 95.0))), Vec::<&str>::new(), "96.9 % is not at it");
    }

    #[test]
    fn a_tool_that_gives_only_shares_counts_too() {
        // HWiNFO: "CPU PPT Limit" 99.6 % with "CPU PPT" 87.6 W -> the limit follows
        let p = Pair::share(Some(99.6), Some(87.6)).unwrap();
        assert!((p.limit.unwrap() - 87.95).abs() < 0.01);
        let l = Limiters { ppt: Some(p), tdc: Pair::share(Some(81.0), None), source: "smu", origin: "hwinfo", ..Limiters::default() };
        assert_eq!(l.tdc.unwrap().limit, None, "a share without its value: no limit made up");
        assert_eq!(decide(Some(&l), None), (Some(vec!["power"]), Some("smu")));
        let heat = Limiters { thm: Pair::share(Some(99.2), None), source: "smu", origin: "hwinfo", ..Limiters::default() };
        assert_eq!(reasons_of(&heat), ["thermal"]);
        assert_eq!(Pair::share(Some(f32::NAN), Some(1.0)), None);
        assert_eq!(Pair::share(None, Some(1.0)), None);
        assert_eq!(Pair::share(Some(0.0), Some(5.0)).unwrap().limit, None, "a 0 % share gives no limit");
    }

    #[test]
    fn status_bits_alone_are_msr() {
        let intel = Limiters { power_flag: true, source: "msr", origin: "hwinfo", ..Limiters::default() };
        assert_eq!(decide(Some(&intel), Some(false)), (Some(vec!["power"]), Some("msr")));
        let calm = Limiters { source: "msr", origin: "hwinfo", ..Limiters::default() };
        assert_eq!(decide(Some(&calm), None), (Some(vec![]), Some("msr")), "the bits are read and none is set");
        let hot = Limiters { thermal_flag: true, current_flag: true, source: "msr", origin: "hwinfo", ..Limiters::default() };
        assert_eq!(reasons_of(&hot), ["current", "thermal"]);
    }

    #[test]
    fn without_a_measured_source_only_a_windows_limit_is_reported() {
        assert_eq!(decide(None, Some(true)), (Some(vec!["os"]), Some("os")));
        assert_eq!(decide(None, Some(false)), (None, None), "Windows' 100 % is no answer on a Ryzen at its cap");
        assert_eq!(decide(None, None), (None, None));
        // a tool's reading with no limiter in it is nothing measured
        let empty = Limiters { source: "smu", origin: "lhm", ..Limiters::default() };
        assert_eq!(decide(Some(&empty), Some(false)), (None, None));
    }

    #[test]
    fn nonsense_pairs_are_dropped() {
        assert_eq!(Pair::of(Some(80.0), Some(0.0)), None);
        assert_eq!(Pair::of(Some(f32::NAN), Some(88.0)), None);
        assert_eq!(Pair::of(Some(-1.0), Some(88.0)), None);
        assert_eq!(Pair::of(Some(80.0), None), None, "a value without its limit (LHM 0.9.6's Zen 4 table): no pair");
        assert_eq!(Pair::of(None, Some(88.0)), None);
    }

    #[test]
    fn sensor_support_comes_first_and_hwinfo_fills_in() {
        let lhm = Limiters { ppt: Pair::of(Some(87.0), Some(88.0)), source: "smu", origin: "lhm", ..Limiters::default() };
        let hw = Limiters {
            ppt: Pair::share(Some(50.0), Some(44.0)),
            edc: Pair::share(Some(99.0), Some(148.0)),
            thermal_flag: true,
            source: "smu",
            origin: "hwinfo",
            ..Limiters::default()
        };
        let m = merge(Some(lhm), Some(hw)).unwrap();
        assert_eq!(m.ppt, lhm.ppt);
        assert_eq!(m.edc, hw.edc);
        assert!(m.thermal_flag);
        assert_eq!((m.source, m.origin), ("smu", "lhm"));
        assert_eq!(reasons_of(&m), ["power", "current", "thermal"]);
        // Sensor Support without limiters (LHM 0.9.6 on a Zen 5) and HWiNFO with them: HWiNFO's
        let bare = Limiters { source: "smu", origin: "lhm", ..Limiters::default() };
        assert_eq!(merge(Some(bare), Some(hw)).unwrap().origin, "hwinfo");
        assert_eq!(merge(None, Some(hw)), Some(hw));
        assert_eq!(merge(None, None), None);
        let flags = Limiters { power_flag: true, source: "msr", origin: "hwinfo", ..Limiters::default() };
        assert_eq!(merge(Some(bare), Some(flags)).unwrap().source, "msr");
    }
}
