//! Groupe : rôles et formation des compagnons.
//!
//! Les règles de groupe sont celles d'ArchCore (5 membres au plus, chef en tête, partage de l'expérience par
//! dégâts ou par niveau, visibilité mutuelle) ; le moteur ne fait que placer les compagnons autour du maître
//! et choisir un rôle d'après la classe.

use crate::world::{ClassKind, Pos};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Au contact, prend les coups.
    Tank,
    /// Dégâts à distance.
    Damage,
    /// Lanceur : dégâts, soins quand il en a.
    Support,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Tank => "tank",
            Role::Damage => "damage",
            Role::Support => "support",
        }
    }
}

pub fn role_of(kind: ClassKind) -> Role {
    match kind {
        ClassKind::Melee | ClassKind::Unknown => Role::Tank,
        ClassKind::Ranged => Role::Damage,
        ClassKind::Caster => Role::Support,
    }
}

/// Décalage (dx, dz) du compagnon `index` parmi `count`, en arc derrière le maître (relativement à la
/// direction maître → bot), pour que plusieurs compagnons ne se superposent pas.
pub fn formation_offset(index: usize, count: usize, distance: f64) -> (f64, f64) {
    let count = count.max(1);
    let spread = std::f64::consts::FRAC_PI_2; // arc de 90°
    let angle = if count == 1 { 0.0 } else { -spread / 2.0 + spread * index as f64 / (count - 1) as f64 };
    (distance * angle.sin(), distance * angle.cos())
}

/// Point de suivi : à `distance` du maître, du côté du bot, décalé selon sa place dans la formation.
pub fn follow_point(master: Pos, me: Pos, distance: f64, index: usize, count: usize) -> Pos {
    let (mut dx, mut dz) = ((me.x - master.x) as f64, (me.z - master.z) as f64);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1.0 {
        dx = 0.0;
        dz = 1.0;
    } else {
        dx /= len;
        dz /= len;
    }
    let (ox, oz) = formation_offset(index, count, distance);
    // Base (dx, dz) et sa perpendiculaire (-dz, dx).
    let x = master.x as f64 + dz * -ox + dx * oz;
    let z = master.z as f64 + dx * ox + dz * oz;
    Pos::new(x as f32, master.y, z as f32)
}

/// Bot autonome libre qu'on peut grouper : niveau, position, classe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartyCandidate {
    pub level: i32,
    pub pos: Pos,
    pub class: ClassKind,
}

/// Groupes de bots à former parmi `cands` : membres à `radius` unités au plus du premier choisi et à `level_gap`
/// niveaux au plus de lui, `size` membres au plus (2 au moins), des rôles variés d'abord (tank, dégâts, soutien), puis
/// les plus proches. Chaque groupe rend ses indices, chef en tête : un tank s'il y en a un, sinon le plus haut niveau.
pub fn form_parties(cands: &[PartyCandidate], size: usize, radius: f64, level_gap: i32) -> Vec<Vec<usize>> {
    let size = size.clamp(2, 5);
    let mut order: Vec<usize> = (0..cands.len()).collect();
    order.sort_by(|a, b| cands[*b].level.cmp(&cands[*a].level).then(a.cmp(b)));
    let mut used = vec![false; cands.len()];
    let mut out = Vec::new();
    for &seed in &order {
        if used[seed] {
            continue;
        }
        let s = cands[seed];
        let mut others: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&j| j != seed && !used[j] && (cands[j].level - s.level).abs() <= level_gap && cands[j].pos.dist2d(s.pos) <= radius)
            .collect();
        let mut group = vec![seed];
        while group.len() < size && !others.is_empty() {
            let roles: Vec<Role> = group.iter().map(|&g| role_of(cands[g].class)).collect();
            // Un rôle absent du groupe d'abord, puis le plus proche.
            let (k, _) = others
                .iter()
                .enumerate()
                .min_by(|(_, &a), (_, &b)| {
                    let na = roles.contains(&role_of(cands[a].class));
                    let nb = roles.contains(&role_of(cands[b].class));
                    na.cmp(&nb).then(cands[a].pos.dist2d(s.pos).total_cmp(&cands[b].pos.dist2d(s.pos)))
                })
                .unwrap();
            group.push(others.remove(k));
        }
        if group.len() < 2 {
            continue;
        }
        // Chef : le tank du plus haut niveau, sinon le plus haut niveau (ordre déjà par niveau).
        if let Some(t) = group.iter().position(|&g| role_of(cands[g].class) == Role::Tank) {
            group.swap(0, t);
        }
        for &g in &group {
            used[g] = true;
        }
        out.push(group);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles() {
        assert_eq!(role_of(ClassKind::Melee), Role::Tank);
        assert_eq!(role_of(ClassKind::Ranged), Role::Damage);
        assert_eq!(role_of(ClassKind::Caster), Role::Support);
    }

    #[test]
    fn formation() {
        let master = Pos::new(0.0, 0.0, 0.0);
        let me = Pos::new(0.0, 0.0, 1000.0);
        let p = follow_point(master, me, 300.0, 0, 1);
        assert!((p.dist2d(master) - 300.0).abs() < 1e-3 && p.z > 0.0, "{p:?}");
        // Trois compagnons : trois points distincts, tous à 300 du maître.
        let pts: Vec<Pos> = (0..3).map(|i| follow_point(master, me, 300.0, i, 3)).collect();
        for p in &pts {
            assert!((p.dist2d(master) - 300.0).abs() < 1e-3);
        }
        assert!(pts[0].dist2d(pts[1]) > 100.0 && pts[1].dist2d(pts[2]) > 100.0);
        // Bot sur le maître : direction par défaut.
        assert!(follow_point(master, master, 300.0, 0, 1).dist2d(master) > 299.0);
    }

    #[test]
    fn groupes_de_bots() {
        let c = |level, x: f32, class| PartyCandidate { level, pos: Pos::new(x, 0.0, 0.0), class };
        let cands = [
            c(10, 0.0, ClassKind::Caster),
            c(11, 500.0, ClassKind::Caster),
            c(9, 800.0, ClassKind::Melee),
            c(10, 900.0, ClassKind::Ranged),
            c(30, 100.0, ClassKind::Melee),   // trop haut
            c(10, 50_000.0, ClassKind::Melee), // trop loin
        ];
        let g = form_parties(&cands, 3, 5000.0, 3);
        assert_eq!(g.len(), 1, "{g:?}");
        // Le tank mène ; les rôles sont variés : un lanceur et l'archer plutôt que le second lanceur.
        assert_eq!(g[0][0], 2);
        let mut members = g[0].clone();
        members.sort();
        assert_eq!(members, vec![1, 2, 3]);
        // Seul : pas de groupe.
        assert!(form_parties(&cands[4..], 3, 5000.0, 3).is_empty());
        // Deux groupes de deux.
        let g = form_parties(&cands[..4], 2, 5000.0, 3);
        assert_eq!(g.len(), 2);
    }
}
