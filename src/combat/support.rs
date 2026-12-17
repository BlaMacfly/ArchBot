//! Soutien : soins et renforcements, pour le bot et ses alliés (membres de son groupe, maître d'un compagnon).
//!
//! Le moteur ne lance que les compétences réellement apprises ([`SkillView`]) et laisse le serveur appliquer leurs
//! règles : un soin ou un renforcement « sur un ami » (`on_friend`) vise l'allié, à portée de la compétence (le
//! serveur refuse au-delà) ; une compétence de groupe (`party`) se lance sur soi et touche les membres du groupe à
//! `area` unités ; une compétence amie ordinaire ne touche que son lanceur.

use super::classes::profile;
use crate::world::{has_effect, ActiveEffect, EntityId, Pos, SelfView, SkillView};

/// Un allié soigné ou renforcé : membre du groupe ou maître, en vie.
#[derive(Clone, Debug, PartialEq)]
pub struct Ally<'a> {
    pub id: EntityId,
    pub pos: Pos,
    pub hp_ratio: f64,
    pub effects: &'a [ActiveEffect],
}

/// Ce que le soutien demande : lancer `skill` sur `target`, qui se trouve en `at` ; à `range` unités au plus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub skill: u32,
    pub tid: u32,
    pub target: EntityId,
    pub at: Pos,
    pub range: f64,
    pub heal: bool,
    /// Purge d'un allié.
    pub purge: bool,
}

/// Un allié est soigné sous cette part de PV.
pub const ALLY_HEAL_BELOW: f64 = 0.6;
/// Seuil d'un soigneur de groupe (rôle de soutien) : il soigne plus tôt.
pub const HEALER_ALLY_HEAL_BELOW: f64 = 0.8;
/// Part de PM gardée hors des renforcements (pour combattre et soigner).
pub const BUFF_MP_RESERVE: f64 = 0.3;
/// Un allié plus loin que cela n'est pas rejoint pour un renforcement.
pub const BUFF_REACH: f64 = 1500.0;

fn range_of(me: &SelfView, s: &SkillView) -> f64 {
    if s.range > 0.0 {
        s.range
    } else {
        me.attack_range.max(50.0)
    }
}

fn payable(me: &SelfView, s: &SkillView, reserve: f64) -> bool {
    s.ready && s.cost_mp <= me.mp - (me.mp_max as f64 * reserve) as i32
}

/// Soin le plus urgent : le bot sous le seuil de sa classe, ou l'allié le plus blessé sous `ally_below` ([`ALLY_HEAL_BELOW`],
/// [`HEALER_ALLY_HEAL_BELOW`] pour un soigneur de groupe). Pour
/// un allié, une compétence de soin « sur un ami », ou de groupe s'il est dans la zone. `skip` : essais récents à ne pas
/// répéter (compétence, cible).
pub fn pick_heal(me: &SelfView, allies: &[Ally], skills: &[SkillView], ally_below: f64, skip: &dyn Fn(u32, EntityId) -> bool) -> Option<Plan> {
    let heals: Vec<&SkillView> = skills.iter().filter(|s| s.heals && !s.offensive && payable(me, s, 0.0)).collect();
    if heals.is_empty() {
        return None;
    }
    let mut hurt: Vec<(f64, Option<&Ally>)> = Vec::new();
    if me.hp_ratio() < profile(me.class).heal_below {
        hurt.push((me.hp_ratio(), None));
    }
    hurt.extend(allies.iter().filter(|a| a.hp_ratio < ally_below).map(|a| (a.hp_ratio, Some(a))));
    hurt.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, who) in hurt {
        let best = match who {
            None => heals.iter().filter(|s| !skip(s.id, me.id)).max_by_key(|s| s.level).map(|s| plan(me, s, me.id, me.pos, true)),
            Some(a) => heals
                .iter()
                .filter_map(|s| {
                    if s.on_friend && !skip(s.id, a.id) {
                        Some(plan(me, s, a.id, a.pos, true))
                    } else if s.party && s.area > 0.0 && me.pos.dist2d(a.pos) <= s.area && !skip(s.id, me.id) {
                        Some(plan(me, s, me.id, me.pos, true))
                    } else {
                        None
                    }
                })
                .max_by_key(|p| skills.iter().find(|s| s.id == p.skill).map(|s| s.level).unwrap_or(0)),
        };
        if best.is_some() {
            return best;
        }
    }
    None
}

/// Purge d'un allié étourdi ou ralenti : le plus proche à qui une compétence retirerait un affaiblissement (`cures`), à
/// [`BUFF_REACH`] au plus.
pub fn pick_purge(me: &SelfView, allies: &[Ally], skills: &[SkillView], skip: &dyn Fn(u32, EntityId) -> bool) -> Option<Plan> {
    skills
        .iter()
        .filter(|s| payable(me, s, 0.0))
        .flat_map(|s| allies.iter().filter(move |a| s.cures.contains(&a.id)).map(move |a| (s, a)))
        .filter(|(s, a)| !skip(s.id, a.id) && me.pos.dist2d(a.pos) <= BUFF_REACH)
        .min_by(|x, y| me.pos.dist2d(x.1.pos).total_cmp(&me.pos.dist2d(y.1.pos)))
        .map(|(s, a)| Plan { purge: true, ..plan(me, s, a.id, a.pos, false) })
}

/// Renforcement à entretenir : une compétence amie à effet durable dont l'effet (ou un effet de sa famille) manque au
/// bot, ou à un allié pour une compétence de groupe (dans la zone) ou « sur un ami » (à [`BUFF_REACH`] au plus).
pub fn pick_buff(me: &SelfView, allies: &[Ally], skills: &[SkillView], skip: &dyn Fn(u32, EntityId) -> bool) -> Option<Plan> {
    let mut buffs: Vec<&SkillView> = skills.iter().filter(|s| s.buff && !s.offensive && !s.heals && payable(me, s, BUFF_MP_RESERVE)).collect();
    buffs.sort_by_key(|s| std::cmp::Reverse(s.level));
    for s in buffs {
        let missing = |effects: &[ActiveEffect]| !has_effect(effects, s.tid, s.family);
        if missing(&me.effects) && !skip(s.id, me.id) {
            return Some(plan(me, s, me.id, me.pos, false));
        }
        if s.party && s.area > 0.0 && !skip(s.id, me.id) && allies.iter().any(|a| me.pos.dist2d(a.pos) <= s.area && missing(a.effects)) {
            return Some(plan(me, s, me.id, me.pos, false));
        }
        if s.on_friend {
            if let Some(a) = allies.iter().filter(|a| missing(a.effects) && me.pos.dist2d(a.pos) <= BUFF_REACH && !skip(s.id, a.id)).min_by(|a, b| me.pos.dist2d(a.pos).total_cmp(&me.pos.dist2d(b.pos))) {
                return Some(plan(me, s, a.id, a.pos, false));
            }
        }
    }
    None
}

fn plan(me: &SelfView, s: &SkillView, target: EntityId, at: Pos, heal: bool) -> Plan {
    Plan { skill: s.id, tid: s.tid, target, at, range: if target == me.id { f64::INFINITY } else { range_of(me, s) }, heal, purge: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::ClassKind;

    fn me() -> SelfView {
        SelfView { id: 1, mp: 100, mp_max: 100, attack_range: 100.0, class: ClassKind::Caster, ..Default::default() }
    }
    fn heal_friend() -> SkillView {
        SkillView { id: 10, tid: 110, level: 2, heals: true, on_friend: true, ready: true, cost_mp: 10, range: 800.0, ..Default::default() }
    }
    fn heal_self() -> SkillView {
        SkillView { id: 11, tid: 111, level: 5, heals: true, on_self: true, ready: true, cost_mp: 10, ..Default::default() }
    }
    fn buff(id: u32, family: i32, party: bool, friend: bool) -> SkillView {
        SkillView { id, tid: 100 + id, level: 1, buff: true, party, on_friend: friend, area: if party { 900.0 } else { 0.0 }, ready: true, cost_mp: 10, duration_ms: 60_000, family, ..Default::default() }
    }
    const NO: &dyn Fn(u32, EntityId) -> bool = &|_, _| false;

    #[test]
    fn soin_du_plus_blesse() {
        let skills = [heal_friend(), heal_self()];
        let effects = [];
        let a = Ally { id: 2, pos: Pos::new(1000.0, 0.0, 0.0), hp_ratio: 0.3, effects: &effects };
        // Allié blessé : le soin sur un ami, à 800 unités (le moteur s'approchera).
        let p = pick_heal(&me(), std::slice::from_ref(&a), &skills, ALLY_HEAL_BELOW, NO).unwrap();
        assert_eq!((p.skill, p.target, p.range), (10, 2, 800.0));
        // Le bot plus blessé que l'allié : il se soigne d'abord, avec sa meilleure compétence.
        let hurt = SelfView { hp: 20, hp_max: 100, ..me() };
        assert_eq!(pick_heal(&hurt, std::slice::from_ref(&a), &skills, ALLY_HEAL_BELOW, NO).map(|p| (p.skill, p.target)), Some((11, 1)));
        // Allié à 70 % : pas de soin.
        let ok = Ally { hp_ratio: 0.7, ..a.clone() };
        assert_eq!(pick_heal(&me(), std::slice::from_ref(&ok), &skills, ALLY_HEAL_BELOW, NO), None);
        // Soigneur de groupe : il soigne dès 80 %.
        assert_eq!(pick_heal(&me(), std::slice::from_ref(&ok), &skills, HEALER_ALLY_HEAL_BELOW, NO).map(|p| p.target), Some(2));
        // Seulement un soin sur soi : l'allié n'est pas soigné.
        assert_eq!(pick_heal(&me(), std::slice::from_ref(&a), &[heal_self()], ALLY_HEAL_BELOW, NO), None);
        // Essai récent sur cet allié : écarté.
        assert_eq!(pick_heal(&me(), &[a], &skills, ALLY_HEAL_BELOW, &|s, t| s == 10 && t == 2), None);
    }

    #[test]
    fn soin_de_groupe_dans_la_zone() {
        let party_heal = SkillView { id: 12, tid: 112, heals: true, party: true, area: 900.0, ready: true, ..Default::default() };
        let effects = [];
        let near = Ally { id: 2, pos: Pos::new(500.0, 0.0, 0.0), hp_ratio: 0.3, effects: &effects };
        assert_eq!(pick_heal(&me(), std::slice::from_ref(&near), std::slice::from_ref(&party_heal), ALLY_HEAL_BELOW, NO).map(|p| p.target), Some(1), "lancé sur soi");
        let far = Ally { pos: Pos::new(2000.0, 0.0, 0.0), ..near };
        assert_eq!(pick_heal(&me(), &[far], &[party_heal], ALLY_HEAL_BELOW, NO), None, "hors de la zone");
    }

    #[test]
    fn purge_de_l_allie_etourdi() {
        // Comme Disentangle : vise un ennemi ou un ami, retire étourdissement et ralentissement.
        let s = SkillView { id: 20, offensive: true, on_friend: true, ready: true, cost_mp: 50, range: 600.0, cures: vec![3, 4], ..Default::default() };
        let at = |id, x| Ally { id, pos: Pos::new(x, 0.0, 0.0), hp_ratio: 1.0, effects: &[] };
        let allies = [at(2, 100.0), at(3, 900.0), at(4, 400.0)];
        let p = pick_purge(&me(), &allies, std::slice::from_ref(&s), NO).unwrap();
        assert_eq!((p.target, p.range, p.purge, p.heal), (4, 600.0, true, false), "le plus proche des affaiblis");
        assert_eq!(pick_purge(&me(), &allies, std::slice::from_ref(&s), &|_, t| t == 4).map(|p| p.target), Some(3), "essai récent écarté");
        assert_eq!(pick_purge(&me(), &allies[..1], std::slice::from_ref(&s), NO), None, "personne d'affaibli");
        assert_eq!(pick_purge(&me(), &allies, &[SkillView { ready: false, ..s }], NO), None, "pas prête");
    }

    #[test]
    fn renforcements_entretenus() {
        let skills = [buff(1, 7, false, false), buff(2, 0, false, true), buff(3, 0, true, false)];
        let mut me = me();
        // Rien porté : le premier renforcement sur soi.
        assert_eq!(pick_buff(&me, &[], &skills, NO).map(|p| (p.skill, p.target)), Some((1, 1)));
        // Un effet de la même famille (7) suffit pour le premier.
        me.effects = vec![ActiveEffect { tid: 999, family: 7 }, ActiveEffect { tid: 102, family: 0 }, ActiveEffect { tid: 103, family: 0 }];
        assert_eq!(pick_buff(&me, &[], &skills, NO), None, "tout est porté");
        // Un allié sans effet : sur un ami (le plus proche à 1500 au plus), ou de groupe s'il est dans la zone.
        let none = [];
        let a = Ally { id: 2, pos: Pos::new(1200.0, 0.0, 0.0), hp_ratio: 1.0, effects: &none };
        assert_eq!(pick_buff(&me, std::slice::from_ref(&a), &skills, NO).map(|p| (p.skill, p.target)), Some((2, 2)));
        let close = Ally { pos: Pos::new(400.0, 0.0, 0.0), ..a.clone() };
        assert_eq!(pick_buff(&me, std::slice::from_ref(&close), &[buff(3, 0, true, false)], NO).map(|p| (p.skill, p.target)), Some((3, 1)));
        let far = Ally { pos: Pos::new(1600.0, 0.0, 0.0), ..a };
        assert_eq!(pick_buff(&me, &[far], &skills, NO), None, "trop loin");
        // Réserve de PM : pas de renforcement sous 30 % + coût.
        let low = SelfView { mp: 35, effects: Vec::new(), ..me.clone() };
        assert_eq!(pick_buff(&low, &[], &skills, NO), None);
    }
}
