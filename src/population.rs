//! Population : noms, modèles et cadence d'apparition des bots autonomes.

use rand::Rng;
use std::time::{Duration, Instant};

const ONSETS: &[&str] = &["", "b", "br", "c", "d", "dr", "f", "g", "gr", "h", "k", "kr", "l", "m", "n", "p", "r", "s", "sh", "t", "th", "v", "z"];
const NUCLEI: &[&str] = &["a", "e", "i", "o", "u", "ae", "ia", "ei", "ou", "y"];
const CODAS: &[&str] = &["", "", "l", "n", "r", "s", "th", "m", "k", "d", "nd", "rn", "x"];

/// Nom plausible de 4 à 10 lettres, première en majuscule, syllabes au hasard.
pub fn generate_name(rng: &mut impl Rng) -> String {
    loop {
        let syllables = rng.gen_range(2..=3);
        let mut name = String::new();
        for i in 0..syllables {
            name.push_str(ONSETS[rng.gen_range(0..ONSETS.len())]);
            name.push_str(NUCLEI[rng.gen_range(0..NUCLEI.len())]);
            if i + 1 == syllables || rng.gen_bool(0.4) {
                name.push_str(CODAS[rng.gen_range(0..CODAS.len())]);
            }
        }
        if (4..=10).contains(&name.len()) {
            let mut c = name.chars();
            return c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default();
        }
    }
}

/// Modèle à créer : un des `allowed` s'ils sont parmi `available`, sinon un des `available`.
pub fn pick_template(rng: &mut impl Rng, allowed: &[u32], available: &[u32]) -> Option<u32> {
    let pool: Vec<u32> = if allowed.is_empty() { available.to_vec() } else { allowed.iter().copied().filter(|t| available.contains(t)).collect() };
    if pool.is_empty() {
        return None;
    }
    Some(pool[rng.gen_range(0..pool.len())])
}

/// Niveau de départ : tiré entre `min` et `max` (0 : niveau du modèle, rendu `None`).
pub fn random_level(rng: &mut impl Rng, min: i32, max: i32) -> Option<i32> {
    let (lo, hi) = (min.max(0), max.max(min).max(0));
    if hi == 0 {
        return None;
    }
    Some(rng.gen_range(lo.max(1)..=hi))
}

/// Durée de session d'un bot autonome : entre 50 % et 150 % de `rotation_minutes` (0 : sans fin).
pub fn session_length(rng: &mut impl Rng, rotation_minutes: u64) -> Option<Duration> {
    if rotation_minutes == 0 {
        return None;
    }
    let secs = rotation_minutes * 60;
    Some(Duration::from_secs(rng.gen_range(secs / 2..=secs * 3 / 2)))
}

/// Un bot de niveau `level` est à remettre à zéro (`ArchBot.ResetLevel`, 0 : jamais).
pub fn due_for_reset(level: i32, reset_level: i32) -> bool {
    reset_level > 0 && level >= reset_level
}

/// Un bot autonome candidat au départ quand la population visée baisse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leaver {
    /// Identifiant de session (ou tout identifiant stable chez l'hôte).
    pub id: u32,
    pub in_combat: bool,
    pub dead: bool,
}

/// Bots à faire sortir pour ramener la population autonome `autonomous` à `target`, au plus `max` d'un coup :
/// d'abord ceux qui sont hors combat et vivants (comme un joueur qui se déconnecte au calme), dans l'ordre des
/// identifiants (les derniers entrés d'abord) ; ceux qui combattent ou sont morts ne partent que s'il n'y a pas
/// assez de bots au calme et seulement au bout de `patience_out` (vrai : on n'attend plus qu'ils se libèrent).
/// Les compagnons ne sont jamais candidats (l'hôte ne les passe pas).
pub fn leavers(candidates: &[Leaver], autonomous: usize, target: usize, max: usize, patience_out: bool) -> Vec<u32> {
    let surplus = autonomous.saturating_sub(target).min(max);
    if surplus == 0 {
        return Vec::new();
    }
    let mut calm: Vec<u32> = candidates.iter().filter(|c| !c.in_combat && !c.dead).map(|c| c.id).collect();
    calm.sort_unstable_by(|a, b| b.cmp(a));
    let mut out: Vec<u32> = calm.into_iter().take(surplus).collect();
    if out.len() < surplus && patience_out {
        let mut busy: Vec<u32> = candidates.iter().filter(|c| c.in_combat || c.dead).map(|c| c.id).collect();
        busy.sort_unstable_by(|a, b| b.cmp(a));
        out.extend(busy.into_iter().take(surplus - out.len()));
    }
    out
}

/// Horaire de population : pourcentage de la population de référence pour chaque heure, de 0 h à 23 h.
pub type Schedule = [u16; 24];

/// Pourcentage de l'horaire à `hour:minute`, glissant d'une heure à la suivante (23 h rejoint 0 h) pour que la
/// population monte et descende peu à peu, sans palier brutal.
pub fn schedule_percent(s: &Schedule, hour: u32, minute: u32) -> f64 {
    let h = (hour % 24) as usize;
    let (cur, next) = (f64::from(s[h]), f64::from(s[(h + 1) % 24]));
    cur + (next - cur) * f64::from(minute.min(59)) / 60.0
}

/// Population visée par l'horaire : la part `percent` de la population de référence `base`, arrondie à l'inférieur.
pub fn scheduled_target(base: usize, percent: f64) -> usize {
    (base as f64 * percent.max(0.0) / 100.0 + 1e-9).floor() as usize
}

/// Population de référence qui donne `target` bots au pourcentage `percent` (la plus petite), pour qu'un
/// changement manuel (`/bot spawn`, `/bot despawn`) tienne quand l'horaire est actif ; `None` à 0 %.
pub fn base_for(target: usize, percent: f64) -> Option<usize> {
    (percent > 0.0).then(|| ((target as f64 * 100.0 / percent) - 1e-9).ceil().max(0.0) as usize)
}

/// Cadence des entrées en jeu : une au plus par intervalle.
#[derive(Clone, Debug)]
pub struct SpawnPacer {
    interval: Duration,
    next_at: Option<Instant>,
}

impl SpawnPacer {
    pub fn new(interval: Duration) -> Self {
        SpawnPacer { interval, next_at: None }
    }

    /// Vrai si une entrée peut avoir lieu maintenant (et en note une).
    pub fn take(&mut self, now: Instant) -> bool {
        if self.next_at.is_some_and(|t| now < t) {
            return false;
        }
        self.next_at = Some(now + self.interval);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn horaire_de_population() {
        let mut s: Schedule = [100; 24];
        s[2] = 20;
        s[3] = 40;
        s[23] = 50;
        s[0] = 150;
        // Pourcentage glissant d'une heure à la suivante, 23 h rejoignant 0 h.
        assert_eq!(schedule_percent(&s, 2, 0), 20.0);
        assert_eq!(schedule_percent(&s, 2, 30), 30.0);
        assert_eq!(schedule_percent(&s, 23, 30), 100.0);
        assert_eq!(schedule_percent(&s, 47, 0), 50.0, "heure ramenée sur 24");
        // Part de la population de référence, arrondie à l'inférieur.
        assert_eq!(scheduled_target(20, 30.0), 6);
        assert_eq!(scheduled_target(20, 150.0), 30);
        assert_eq!(scheduled_target(7, 50.0), 3);
        assert_eq!(scheduled_target(20, 0.0), 0);
        // La référence recalculée redonne exactement la cible voulue jusqu'à 100 %.
        for pct in [5.0, 30.0, 33.3, 50.0, 70.0, 99.0, 100.0] {
            for t in 0..60 {
                let b = base_for(t, pct).unwrap();
                assert_eq!(scheduled_target(b, pct), t, "{t} bots à {pct} % (référence {b})");
            }
        }
        assert_eq!(base_for(5, 0.0), None);
    }

    #[test]
    fn surplus_de_population() {
        let c = |id, in_combat, dead| Leaver { id, in_combat, dead };
        let bots = [c(1, false, false), c(2, true, false), c(3, false, false), c(4, false, true), c(5, false, false)];
        // Rien à faire sous la cible ou à la cible.
        assert!(leavers(&bots, 5, 5, 4, true).is_empty());
        assert!(leavers(&bots, 5, 8, 4, true).is_empty());
        // 5 → 3 : deux bots au calme, les derniers entrés d'abord.
        assert_eq!(leavers(&bots, 5, 3, 4, false), vec![5, 3]);
        // Au plus `max` par appel.
        assert_eq!(leavers(&bots, 5, 0, 2, false), vec![5, 3]);
        // 5 → 0 : trois au calme ; les occupés attendent tant que la patience n'est pas épuisée.
        assert_eq!(leavers(&bots, 5, 0, 10, false), vec![5, 3, 1]);
        assert_eq!(leavers(&bots, 5, 0, 10, true), vec![5, 3, 1, 4, 2]);
    }

    #[test]
    fn noms() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        for _ in 0..200 {
            let n = generate_name(&mut rng);
            assert!((4..=10).contains(&n.len()), "{n}");
            assert!(n.chars().next().unwrap().is_ascii_uppercase() && n.chars().all(|c| c.is_ascii_alphabetic()), "{n}");
        }
    }

    #[test]
    fn modeles_niveaux_cadence() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(2);
        assert_eq!(pick_template(&mut rng, &[999], &[96, 1]), None, "aucun modèle permis disponible");
        assert_eq!(pick_template(&mut rng, &[96, 999], &[96, 1]), Some(96));
        assert!(matches!(pick_template(&mut rng, &[], &[96, 1]), Some(96 | 1)));
        assert_eq!(random_level(&mut rng, 0, 0), None);
        for _ in 0..50 {
            assert!((5..=9).contains(&random_level(&mut rng, 5, 9).unwrap()));
        }
        assert_eq!(session_length(&mut rng, 0), None);
        let d = session_length(&mut rng, 10).unwrap();
        assert!((300..=900).contains(&d.as_secs()));
        let t0 = Instant::now();
        let mut p = SpawnPacer::new(Duration::from_secs(1));
        assert!(p.take(t0));
        assert!(!p.take(t0 + Duration::from_millis(500)));
        assert!(p.take(t0 + Duration::from_millis(1000)));
    }
}
