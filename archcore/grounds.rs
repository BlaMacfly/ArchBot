//! Terrains de chasse par niveau, tirés des points d'apparition des monstres d'ArchCore.
//!
//! Le monde est découpé en cases de `CELL` unités ; chaque case où apparaissent des monstres est un terrain, avec la
//! liste des niveaux des monstres de son bloc de 3 × 3 cases (les monstres d'un même coin ne sont pas coupés par le
//! quadrillage), s'il y en a au moins `MIN_PREY`. Pour un bot, un terrain convient s'il compte au moins
//! `MIN_PREY` monstres de sa fenêtre de niveau (`ArchBot.TargetLevelBelow` / `TargetLevelAbove`) et pas plus de
//! monstres plus forts que de proies. Le point proposé est le point d'apparition le plus proche du centre de la case,
//! sur un sol praticable hors région sûre. Les invocations, les créatures qu'on ne peut pas attaquer et
//! celles des guerres de siège ne comptent pas.

use super::perception::to_pos;
use crate::world::map::SEGMENT_SIZE;
use crate::world::{WorldCtx, WorldState};
use archbot::world::Pos;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// Côté d'une case, en unités (le rayon d'exploration par défaut).
pub const CELL: f64 = 3000.0;
/// Monstres de la fenêtre de niveau au moins pour qu'un terrain convienne.
pub const MIN_PREY: usize = 6;
/// Terrains proposés au moteur, du plus proche au plus lointain (assez pour qu'il en reste quand les plus proches sont
/// écartés : morts récentes, sol inaccessible).
pub const PROPOSED: usize = 12;

/// Monstre ordinaire, présent dans le monde en temps normal : ni invocation, ni porte, catapulte ou garde de château
/// (retirés hors des guerres de siège).
fn roams(st: &WorldState, m: &crate::world::monsters::Monster) -> bool {
    m.owner.is_none() && m.spawn_id != 0 && !st.monsters.siege_spawns.contains_key(&m.spawn_id)
}

#[derive(Clone, Debug)]
pub struct Ground {
    pub pos: Pos,
    /// Niveaux des monstres qui y apparaissent, triés.
    pub levels: Vec<i32>,
}

impl Ground {
    /// Assez de monstres dans la fenêtre de niveau, et pas plus de monstres plus forts que de proies.
    fn suits(&self, level: i32, below: i32, above: i32) -> bool {
        let (lo, hi) = (level - below, (level + above).max(1));
        let prey = self.levels.iter().filter(|l| (lo..=hi).contains(*l)).count();
        let strong = self.levels.iter().filter(|l| **l > hi).count();
        prey >= MIN_PREY && strong <= prey
    }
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
        let spawns = st.monsters.monsters.iter().filter(|m| roams(st, m) && st.monsters.attackable(m)).map(|m| (to_pos(m.home), m.level as i32));
        Self::from_spawns(spawns, |x, z| !ctx.map.is_blocked(x, z) && !ctx.map.region(x, z).is_some_and(|r| ctx.regions.is_safe(r)))
    }

    /// Terrains qui conviennent à un bot de niveau `level` (fenêtre `below` / `above`), à `max` unités au plus de
    /// `from`, du plus proche au plus lointain, `PROPOSED` au plus.
    pub fn for_level(&self, level: i32, below: i32, above: i32, from: Pos, max: f64) -> Vec<Pos> {
        let mut v: Vec<(f64, Pos)> = self
            .list
            .iter()
            .filter(|g| g.suits(level, below, above))
            .map(|g| (g.pos.dist2d(from), g.pos))
            .filter(|(d, _)| *d <= max)
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().take(PROPOSED).map(|(_, p)| p).collect()
    }
}

/// Côté d'une case de départ : deux départs de la même case ont les mêmes distances.
const START_CELL: f64 = 2000.0;
/// Départs gardés en mémoire.
const STARTS_KEPT: usize = 200;

/// Départs calculés en même temps au plus.
const STARTS_AT_ONCE: usize = 4;

/// Marche réelle (obstacles contournés) depuis quelques départs jusqu'à tous les terrains. Le relief ne change pas : chaque
/// départ n'est calculé qu'une fois, dans un fil à part (plus de cent millisecondes) que le monde n'attend pas. Réservé à
/// la recherche élargie, où la ligne droite trompe : de la ville de Deribel, un terrain à 170 000 unités à vol d'oiseau en
/// demande plus de 900 000 à pied.
#[derive(Debug, Default)]
pub struct Walks {
    from: HashMap<(i64, i64), Vec<(f64, usize)>>,
    asked: HashMap<(i64, i64), Receiver<Vec<(f64, usize)>>>,
}

impl Walks {
    /// Terrains qui conviennent à un bot de niveau `level`, à `max` unités de marche au plus de `from`, du plus proche au
    /// plus lointain, `PROPOSED` au plus, avec leur distance. `None` : calcul en cours, redemander plus tard. `max` est le
    /// même à chaque appel.
    #[allow(clippy::too_many_arguments)]
    pub fn for_level(&mut self, grounds: &Arc<Grounds>, level: i32, below: i32, above: i32, from: Pos, max: f64, blocked: impl Fn(f64, f64) -> bool + Send + 'static) -> Option<Vec<(f64, Pos)>> {
        let key = ((from.x as f64 / START_CELL).floor() as i64, (from.z as f64 / START_CELL).floor() as i64);
        if !self.from.contains_key(&key) {
            match self.asked.get(&key).map(|r| r.try_recv()) {
                Some(Err(TryRecvError::Empty)) => return None,
                Some(r) => {
                    self.asked.remove(&key);
                    if self.from.len() >= STARTS_KEPT {
                        self.from.clear();
                    }
                    self.from.insert(key, r.unwrap_or_default());
                }
                None => {
                    if self.asked.len() < STARTS_AT_ONCE {
                        let (tx, rx) = channel();
                        let grounds = grounds.clone();
                        std::thread::spawn(move || tx.send(distances(&grounds, from, max, blocked)));
                        self.asked.insert(key, rx);
                    } else {
                        // Résultats que plus personne ne demande : ils laissent la place.
                        let done: Vec<_> = self.asked.iter().filter_map(|(k, r)| r.try_recv().ok().map(|v| (*k, v))).collect();
                        for (k, v) in done {
                            self.asked.remove(&k);
                            self.from.insert(k, v);
                        }
                    }
                    return None;
                }
            }
        }
        Some(self.from[&key].iter().filter(|(d, i)| *d <= max && grounds.list[*i].suits(level, below, above)).take(PROPOSED).map(|(d, i)| (*d, grounds.list[*i].pos)).collect())
    }
}

/// Marche de `from` à chaque terrain (son rang dans la liste), à `max` unités au plus, de la plus courte à la plus longue.
/// Parcours par coût croissant, huit voisins : 5 pour une case de côté, 7 pour une diagonale, jamais à travers un coin.
fn distances(grounds: &Grounds, from: Pos, max: f64, blocked: impl Fn(f64, f64) -> bool) -> Vec<(f64, usize)> {
    let half = (max / SEGMENT_SIZE).ceil() as i64 + 1;
    let side = 2 * half + 1;
    let (ox, oz) = Threats::key(from.x as f64, from.z as f64);
    let (ox, oz) = (ox - half, oz - half);
    // Bordure fermée : le parcours ne sort jamais du carré.
    let mut free: Vec<Option<bool>> = vec![None; (side * side) as usize];
    for i in 0..side {
        for j in [i, (side - 1) * side + i, i * side, i * side + side - 1] {
            free[j as usize] = Some(false);
        }
    }
    let mut open = |i: i64| *free[i as usize].get_or_insert_with(|| !blocked((ox + i % side) as f64 * SEGMENT_SIZE + SEGMENT_SIZE / 2.0, (oz + i / side) as f64 * SEGMENT_SIZE + SEGMENT_SIZE / 2.0));
    // Départ sur du sol bloqué (portail contre un mur) : la case libre la plus proche.
    let center = half * side + half;
    let Some(start) = (0..=5i64).find_map(|k| (-k..=k).flat_map(|dz| (-k..=k).map(move |dx| center + dz * side + dx)).find(|&i| open(i))) else { return Vec::new() };
    let mut cost = vec![u32::MAX; (side * side) as usize];
    cost[start as usize] = 0;
    let last = (max / SEGMENT_SIZE * 5.0) as usize;
    let mut steps: Vec<Vec<i64>> = vec![Vec::new(); last + 8];
    steps[0].push(start);
    for c in 0..=last {
        for i in std::mem::take(&mut steps[c]) {
            if cost[i as usize] != c as u32 {
                continue;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let diagonal = dx != 0 && dz != 0;
                let j = i + dz * side + dx;
                if !open(j) || diagonal && !(open(i + dx) && open(i + dz * side)) {
                    continue;
                }
                let n = c + if diagonal { 7 } else { 5 };
                if (n as u32) < cost[j as usize] {
                    cost[j as usize] = n as u32;
                    steps[n].push(j);
                }
            }
        }
    }
    let mut out: Vec<(f64, usize)> = grounds
        .list
        .iter()
        .enumerate()
        .filter_map(|(n, g)| {
            let (x, z) = Threats::key(g.pos.x as f64, g.pos.z as f64);
            let (x, z) = (x - ox, z - oz);
            let c = ((0..side).contains(&x) && (0..side).contains(&z)).then(|| cost[(z * side + x) as usize])?;
            (c <= last as u32).then(|| (c as f64 * SEGMENT_SIZE / 5.0, n))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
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
        Self::from_spawns(st.monsters.monsters.iter().filter(|m| roams(st, m) && seen.insert(m.spawn_id)).filter_map(|m| {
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
    fn marche_reelle() {
        // Un mur de x = 4000 à 4400, ouvert seulement au-delà de z = 20 000 : le terrain de l'est, plus proche à vol
        // d'oiseau, est plus loin à pied ; un enclos fermé n'est pas proposé.
        let mut all = spawns(8000.0, 0.0, &[3; 8]);
        all.extend(spawns(-12_000.0, 0.0, &[3; 8]));
        all.extend(spawns(0.0, -10_000.0, &[3; 8]));
        let g = Grounds::from_spawns(all, |_, _| true);
        let blocked = |x: f64, z: f64| (4000.0..4400.0).contains(&x) && z < 20_000.0 || (-1600.0..2400.0).contains(&x) && (-12_000.0..-8000.0).contains(&z) && !((-1200.0..2000.0).contains(&x) && (-11_600.0..-8400.0).contains(&z));
        let from = Pos::new(0.0, 0.0, 0.0);
        let near = g.for_level(4, 6, 2, from, 60_000.0);
        assert!(near[0].x > 7000.0, "à vol d'oiseau : {near:?}");
        let (g, mut w) = (Arc::new(g), Walks::default());
        assert!(w.for_level(&g, 4, 6, 2, from, 60_000.0, blocked).is_none(), "le monde n'attend pas");
        let mut ask = |level, max| loop {
            match w.for_level(&g, level, 6, 2, from, max, blocked) {
                Some(v) => return v,
                None => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        };
        let v = ask(4, 60_000.0);
        assert!(v.iter().all(|(_, p)| p.z > -5000.0), "enclos : {v:?}");
        assert!(v[0].1.x < -9000.0 && (11_000.0..15_000.0).contains(&v[0].0), "{v:?}");
        let east = v.iter().find(|(_, p)| p.x > 7000.0).expect("à l'est");
        assert!(east.0 > 35_000.0, "{v:?}");
        assert!(ask(4, 20_000.0).iter().all(|(_, p)| p.x < 0.0));
        assert!(ask(40, 60_000.0).is_empty(), "niveau");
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
