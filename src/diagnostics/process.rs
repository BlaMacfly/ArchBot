//! Processeur et mémoire du processus du serveur, lus auprès du système (Windows, Linux) ; rien ailleurs.

use std::time::{Duration, Instant};

/// Intervalle entre deux relevés.
const SAMPLE_EVERY: Duration = Duration::from_secs(10);

/// Dernier relevé du processus.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Process {
    /// Instant et temps processeur cumulé du dernier relevé.
    last: Option<(Instant, Duration)>,
    /// Part d'un cœur utilisée entre les deux derniers relevés, en pour cent (100 : un cœur entier).
    pub cpu_percent: Option<f64>,
    /// Mémoire résidente, en octets.
    pub memory: Option<u64>,
}

impl Process {
    /// Nouveau relevé si le précédent a plus de `SAMPLE_EVERY`.
    pub fn sample(&mut self, now: Instant) {
        if self.last.is_some_and(|(at, _)| now.saturating_duration_since(at) < SAMPLE_EVERY) {
            return;
        }
        if let Some((cpu, memory)) = read() {
            self.record(now, cpu, memory);
        }
    }

    fn record(&mut self, now: Instant, cpu: Duration, memory: u64) {
        if let Some((at, before)) = self.last {
            let wall = now.saturating_duration_since(at).as_secs_f64();
            if wall > 0.0 {
                self.cpu_percent = Some(cpu.saturating_sub(before).as_secs_f64() / wall * 100.0);
            }
        }
        self.last = Some((now, cpu));
        self.memory = Some(memory);
    }

    /// « processeur 12,3 % d'un cœur, mémoire 285 Mo » ; rien tant que rien n'a été lu.
    pub fn line(&self) -> Option<String> {
        let memory = self.memory? as f64 / (1024.0 * 1024.0);
        let cpu = self.cpu_percent.map(|c| format!("processeur {c:.1} % d'un cœur, ")).unwrap_or_default();
        Some(format!("Serveur : {cpu}mémoire {memory:.0} Mo"))
    }
}

#[cfg(windows)]
fn read() -> Option<(Duration, u64)> {
    use std::ffi::c_void;
    /// `PROCESS_MEMORY_COUNTERS` (psapi.h).
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quotas: [usize; 4],
        pagefile: usize,
        peak_pagefile: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(process: *mut c_void, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut Counters, size: u32) -> i32;
    }
    let (mut created, mut exited, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY : le pseudo-descripteur du processus courant est toujours valide ; chaque pointeur vise une variable locale
    // de la taille attendue (FILETIME : 8 octets, lus ici en u64 sur une machine petit-boutiste).
    let ok = unsafe {
        let me = GetCurrentProcess();
        GetProcessTimes(me, &mut created, &mut exited, &mut kernel, &mut user) != 0 && K32GetProcessMemoryInfo(me, &mut c, c.cb) != 0
    };
    // Temps en centaines de nanosecondes.
    ok.then(|| (Duration::from_nanos((kernel + user).saturating_mul(100)), c.working_set as u64))
}

#[cfg(target_os = "linux")]
fn read() -> Option<(Duration, u64)> {
    // utime et stime : champs 14 et 15 de `stat`, comptés après le nom entre parenthèses ; 100 tops par seconde.
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let mut after = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let ticks: u64 = after.next()?.parse::<u64>().ok()? + after.next()?.parse::<u64>().ok()?;
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: u64 = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse().ok()?;
    Some((Duration::from_millis(ticks * 10), kb * 1024))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn read() -> Option<(Duration, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_de_processeur_entre_deux_releves() {
        let t = Instant::now();
        let mut p = Process::default();
        assert_eq!(p.line(), None);
        p.record(t, Duration::from_secs(5), 300 << 20);
        assert_eq!(p.line().as_deref(), Some("Serveur : mémoire 300 Mo"), "un seul relevé : pas encore de part");
        p.record(t + Duration::from_secs(10), Duration::from_secs(6), 310 << 20);
        assert_eq!(p.line().as_deref(), Some("Serveur : processeur 10.0 % d'un cœur, mémoire 310 Mo"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn releve_du_systeme() {
        let (_, memory) = read().expect("le système donne le temps et la mémoire");
        assert!(memory > 1 << 20, "{memory}");
        let (t, mut p) = (Instant::now(), Process::default());
        p.sample(t);
        let first = p;
        p.sample(t + Duration::from_secs(1));
        assert_eq!(p, first, "pas avant dix secondes");
        p.sample(t + SAMPLE_EVERY);
        assert!(p.cpu_percent.is_some());
    }
}
