//! Terrains de chasse par niveau, tirés des points d'apparition des monstres d'ArchCore.
//!
//! Le monde est découpé en cases de `CELL` unités ; chaque case où apparaissent des monstres est un terrain, avec la
//! liste des niveaux des monstres de son bloc de 3 × 3 cases (les monstres d'un même coin ne sont pas coupés par le
//! quadrillage), s'il y en a au moins `MIN_PREY`. Pour un bot, un terrain convient s'il compte au moins
//! `MIN_PREY` monstres de sa fenêtre de niveau (`ArchBot.TargetLevelBelow` / `TargetLevelAbove`) et pas plus de
//! monstres plus forts que de proies. Le point proposé est le point d'apparition le plus proche du centre de la case,
//! sur un sol praticable hors région sûre. Les invocations et les créatures qu'on ne peut pas attaquer ne comptent pas.

use super::perception::to_pos;
use crate::world::map::SEGMENT_SIZE;
use crate::world::{WorldCtx, WorldState};
use archbot::world::Pos;
use std::collections::{HashMap, HashSet};

/// Côté d'une case, en unités (le rayon d'exploration par défaut).
pub const CELL: f64 = 3000.0;
/// Monstres de la fenêtre de niveau au moins pour qu'un terrain convienne.
pub const MIN_PREY: usize = 6;
/// Terrains proposés au moteur, du plus proche au plus lointain (assez pour qu'il en reste quand les plus proches sont
/// écartés : morts récentes, sol inaccessible).
pub const PROPOSED: usize = 12;

#[derive(Clone, Debug)]
pub struct Ground {
    pub pos: Pos,
    /// Niveaux des monstres qui y apparaissent, triés.
    pub levels: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct Grounds {
    pub list: Vec<Ground>,
}

impl Grounds {
    /// Regroupe des points d'apparition (position, niveau) par case ; `usable(x, z)` : sol praticable hors région sûre.
    pub fn from_spawns(spawns: impl IntoIterator<Item = (Pos, i32)>, usable: impl Fn(f64, f64) -> bool) -> Self {
        let mut cells: HashMap<(i64, i64), Vec<(Pos, i32)>> = HashMap::new();
        for (p, level) in spawns {
            if level <= 0 {
                continue;
            }
            let key = ((p.x as f64 / CELL).floor() as i64, (p.z as f64 / CELL).floor() as i64);
            cells.entry(key).or_default().push((p, level));
        }
        let mut list = Vec::new();
        for (&(kx, kz), v) in &cells {
            let mut levels: Vec<i32> = Vec::new();
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(n) = cells.get(&(kx + dx, kz + dz)) {
                        levels.extend(n.iter().map(|(_, l)| *l));
                    }
                }
            }
            if levels.len() < MIN_PREY {
                continue;
            }
            let n = v.len() as f64;
            let cx = v.iter().map(|(p, _)| p.x as f64).sum::<f64>() / n;
            let cz = v.iter().map(|(p, _)| p.z as f64).sum::<f64>() / n;
            let mut best: Option<(f64, Pos)> = None;
            for (p, _) in v {
                if usable(p.x as f64, p.z as f64) {
                    let d = (p.x as f64 - cx).hypot(p.z as f64 - cz);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, *p));
                    }
                }
            }
            let Some((_, pos)) = best else { continue };
            levels.sort_unstable();
            list.push(Ground { pos, levels });
        }
        // Ordre stable d'un démarrage à l'autre.
        list.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x).then(a.pos.z.total_cmp(&b.pos.z)));
        Grounds { list }
    }

    /// Terrains du monde : points d'apparition des monstres ordinaires qu'on peut attaquer.
    pub fn build(ctx: &WorldCtx, st: &WorldState) -> Self {
        let spawns = st.monsters.monsters.iter().filter(|m| m.owner.is_none() && m.spawn_id != 0 && st.monsters.attackable(m)).map(|m| (to_pos(m.home), m.level as i32));
        Self::from_spawns(spawns, |x, z| !ctx.map.is_blocked(x, z) && !ctx.map.region(x, z).is_some_and(|r| ctx.regions.is_safe(r)))
    }

    /// Terrains qui conviennent à un bot de niveau `level` (fenêtre `below` / `above`), à `max` unités au plus de
    /// `from`, du plus proche au plus lointain, `PROPOSED` au plus.
    pub fn for_level(&self, level: i32, below: i32, above: i32, from: Pos, max: f64) -> Vec<Pos> {
        let (lo, hi) = (level - below, (level + above).max(1));
        let mut v: Vec<(f64, Pos)> = self
            .list
            .iter()
            .filter(|g| {
                let prey = g.levels.iter().filter(|l| (lo..=hi).contains(*l)).count();
                let strong = g.levels.iter().filter(|l| **l > hi).count();
                prey >= MIN_PREY && strong <= prey
            })
            .map(|g| (g.pos.dist2d(from), g.pos))
            .filter(|(d, _)| *d <= max)
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().take(PROPOSED).map(|(_, p)| p).collect()
    }
}

/// Monstre qui attaque de lui-même : son niveau, et les niveaux de cible qu'il attaque (compris).
type Threat = (i32, i32, i32);

/// Cellules de la carte que gardent des monstres qui attaquent d'eux-mêmes : un long trajet les contourne.
#[derive(Clone, Debug, Default)]
pub struct Threats {
    cells: HashMap<(i64, i64), Vec<Threat>>,
}

impl Threats {
    /// Autour de chaque point d'apparition (centre, rayon où ses monstres se promènent et attaquent, monstre). Un rond, et
    /// non le carré exact de leurs promenades : ses coins, rarement visités, boucheraient les passages entre deux groupes.
    pub fn from_spawns(spawns: impl IntoIterator<Item = (Pos, f64, Threat)>) -> Self {
        let mut cells: HashMap<(i64, i64), Vec<Threat>> = HashMap::new();
        for (p, reach, (level, lo, hi)) in spawns {
            let cells_out = reach / SEGMENT_SIZE;
            let k = cells_out.ceil() as i64;
            let (cx, cz) = Self::key(p.x as f64, p.z as f64);
            for dx in -k..=k {
                for dz in -k..=k {
                    if (dx as f64).hypot(dz as f64) > cells_out {
                        continue;
                    }
                    let v = cells.entry((cx + dx, cz + dz)).or_default();
                    match v.iter_mut().find(|t| (t.1, t.2) == (lo, hi)) {
                        Some(t) => t.0 = t.0.max(level),
                        None => v.push((level, lo, hi)),
                    }
                }
            }
        }
        Threats { cells }
    }

    pub fn build(st: &WorldState) -> Self {
        // Un point d'apparition compte une fois, quel que soit le nombre de ses monstres.
        let mut seen = HashSet::new();
        Self::from_spawns(st.monsters.monsters.iter().filter(|m| m.owner.is_none() && m.spawn_id != 0 && seen.insert(m.spawn_id)).filter_map(|m| {
            let a = st.monsters.ai_of(m.cid)?.preemptive.as_ref()?;
            let (mut lo, mut hi) = (i32::MIN, i32::MAX);
            for &(level, above) in &a.forbidden_levels {
                if above {
                    hi = hi.min(level - 1);
                } else {
                    lo = lo.max(level + 1);
                }
            }
            Some((to_pos(m.zone), m.roam.max(0.0) + a.range, (m.level as i32, lo, hi)))
        }))
    }

    fn key(x: f64, z: f64) -> (i64, i64) {
        ((x / SEGMENT_SIZE).floor() as i64, (z / SEGMENT_SIZE).floor() as i64)
    }

    /// Un monstre de plus de `level + above` garde (x, z) et attaque un personnage de niveau `level`.
    pub fn at(&self, x: f64, z: f64, level: i32, above: i32) -> bool {
        self.cells.get(&Self::key(x, z)).is_some_and(|v| v.iter().any(|&(l, lo, hi)| l > level + above && (lo..=hi).contains(&level)))
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawns(cx: f32, cz: f32, levels: &[i32]) -> Vec<(Pos, i32)> {
        levels.iter().enumerate().map(|(i, l)| (Pos::new(cx + 100.0 * i as f32, 0.0, cz + 50.0 * (i % 3) as f32), *l)).collect()
    }

    #[test]
    fn endroits_gardes() {
        // Niveau 30, portée 800, n'attaque pas les niveaux 60 et plus.
        let t = Threats::from_spawns([(Pos::new(10_000.0, 0.0, 10_000.0), 800.0, (30, i32::MIN, 59))]);
        assert!(t.at(10_900.0, 10_000.0, 6, 2));
        assert!(!t.at(12_000.0, 10_000.0, 6, 2), "hors de portée");
        assert!(!t.at(10_000.0, 10_000.0, 28, 2), "à sa mesure");
        assert!(!t.at(10_000.0, 10_000.0, 60, -50), "niveau qu'il n'attaque pas");
    }

    #[test]
    fn terrains_par_niveau() {
        let mut all = Vec::new();
        all.extend(spawns(1500.0, 1500.0, &[2, 3, 3, 4, 4, 5, 5]));
        all.extend(spawns(10_500.0, 1500.0, &[18, 19, 20, 20, 21, 22, 30]));
        all.extend(spawns(40_500.0, 1500.0, &[19, 20, 21, 20, 19, 22]));
        // Case dominée par des plus forts : 6 proies de niveau 20, 7 monstres de niveau 40.
        all.extend(spawns(25_500.0, 1500.0, &[20, 20, 20, 20, 20, 20, 40, 40, 40, 40, 40, 40, 40]));
        // Trop peu de monstres, seuls dans leur bloc.
        all.extend(spawns(60_500.0, 1500.0, &[20, 20, 20]));
        let g = Grounds::from_spawns(all, |_, _| true);
        assert_eq!(g.list.len(), 4);
        let from = Pos::new(0.0, 0.0, 0.0);
        // Niveau 4 : le terrain du village.
        let low = g.for_level(4, 6, 2, from, 50_000.0);
        assert_eq!(low.len(), 1);
        assert!(low[0].x < 3000.0);
        // Niveau 20 : le terrain à 10 500 puis celui à 40 500 ; pas la case dominée, pas celle de trois monstres.
        let mid = g.for_level(20, 6, 2, from, 50_000.0);
        assert_eq!(mid.len(), 2, "{mid:?}");
        assert!(mid[0].x > 9000.0 && mid[0].x < 12_000.0 && mid[1].x > 39_000.0, "{mid:?}");
        // Distance au plus.
        assert_eq!(g.for_level(20, 6, 2, from, 20_000.0).len(), 1);
        // Sol impraticable partout : aucun terrain.
        assert!(Grounds::from_spawns(spawns(1500.0, 1500.0, &[3; 8]), |_, _| false).list.is_empty());
        // Un coin de six monstres coupé en deux par le quadrillage (trois de chaque côté de x = 3000) : deux terrains.
        let coin = Grounds::from_spawns(spawns(2750.0, 1500.0, &[3; 6]), |_, _| true);
        assert_eq!(coin.list.len(), 2, "{:?}", coin.list);
        assert_eq!(coin.for_level(4, 6, 2, Pos::new(0.0, 0.0, 0.0), 50_000.0).len(), 2);
    }
}
