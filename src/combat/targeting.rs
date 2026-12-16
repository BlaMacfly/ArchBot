//! Choix de la cible.
//!
//! Règles d'ArchLord retenues (ArchCore) : un monstre ne s'en prend qu'à ceux qui l'ont frappé (sauf les
//! monstres « préventifs »), poursuit jusqu'à 5000 unités et retient ses agresseurs 30 s ; le butin
//! appartient 30 s au tueur. Un bot n'attaque donc pas un monstre déjà engagé par un autre joueur (hors
//! groupe), choisit des monstres de niveau proche du sien, et riposte toujours à qui le frappe.

use super::classes;
use crate::config::BotConfig;
use crate::world::{EntityId, MonsterView, PlayerView, SelfView};

/// Résumé des menaces : monstres vivants qui ont le bot parmi leurs agresseurs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Threat {
    pub count: usize,
    pub max_level: i32,
    /// Distance du plus proche.
    pub nearest: f64,
}

pub fn assess(me: &SelfView, monsters: &[MonsterView]) -> Threat {
    let mut t = Threat { count: 0, max_level: 0, nearest: f64::INFINITY };
    for m in monsters.iter().filter(|m| m.alive && m.aggro_me) {
        t.count += 1;
        t.max_level = t.max_level.max(m.level);
        t.nearest = t.nearest.min(me.pos.dist2d(m.pos));
    }
    t
}

/// Marge ajoutée à la vue d'un monstre qui attaque de lui-même : il se promène et le bot bouge pendant le combat.
const PACK_MARGIN: f64 = 200.0;
/// Monstres de plus qu'un groupe affronte par membre en plus.
const PACK_PER_ALLY: u32 = 2;
/// Coût, en unités de distance, de chaque monstre de plus à affronter avec une cible.
const PACK_COST: f64 = 700.0;

/// Remplit `MonsterView::pack` : le monstre visé, et ceux qui attaqueraient d'eux-mêmes un bot venu le combattre, depuis
/// l'endroit où il se tiendrait (à portée d'arme, du côté d'où il arrive).
pub fn set_packs(me: &SelfView, monsters: &mut [MonsterView]) {
    let reach = classes::engagement_distance(me.class, me.attack_range);
    let packs: Vec<u32> = monsters
        .iter()
        .map(|m| {
            let stand = reach + m.hit_range;
            let spot = if me.pos.dist2d(m.pos) > stand { me.pos.at_distance_from(m.pos, stand) } else { me.pos };
            1 + monsters.iter().filter(|o| o.id != m.id && o.alive && o.aggressive > 0.0 && spot.dist2d(o.pos) <= o.aggressive + PACK_MARGIN).count() as u32
        })
        .collect();
    for (m, n) in monsters.iter_mut().zip(packs) {
        m.pack = n;
    }
}

/// Pas plus de monstres à la fois que le bot n'en accepte (`max_pack`, 0 : sans limite), son groupe compris.
fn pack_ok(me: &SelfView, m: &MonsterView, cfg: &BotConfig) -> bool {
    let allies = me.party.as_ref().map(|p| p.members.len().saturating_sub(1) as u32).unwrap_or(0);
    cfg.max_pack == 0 || m.aggro_me || m.aggro_party || m.pack <= cfg.max_pack + PACK_PER_ALLY * allies
}

/// Le monstre peut être pris pour cible par un bot autonome : vivant, attaquable, dans la fenêtre de niveau,
/// pas déjà engagé par quelqu'un d'autre (sauf le groupe), à portée de perception, non écarté.
pub fn eligible(me: &SelfView, m: &MonsterView, cfg: &BotConfig, blacklist: &[EntityId]) -> bool {
    m.alive
        && m.attackable
        && !blacklist.contains(&m.id)
        // Un monstre qu'une quête demande compte même trop faible (début d'une suite de quêtes).
        && (m.level >= me.level - cfg.target_level_below || m.quest)
        && m.level <= (me.level + cfg.target_level_above).max(1)
        && pack_ok(me, m, cfg)
        && (!m.aggro_others || m.aggro_party || m.aggro_me)
        && me.pos.dist2d(m.pos) <= cfg.scan_radius
}

/// Parmi les agresseurs : le plus proche, à PV égaux le plus faible (il tombe plus vite).
pub fn most_threatening(me: &SelfView, monsters: &[MonsterView], blacklist: &[EntityId]) -> Option<EntityId> {
    monsters
        .iter()
        .filter(|m| m.alive && m.attackable && m.aggro_me && !blacklist.contains(&m.id))
        .min_by(|a, b| {
            let (da, db) = (me.pos.dist2d(a.pos), me.pos.dist2d(b.pos));
            da.total_cmp(&db).then(a.hp.cmp(&b.hp))
        })
        .map(|m| m.id)
}

/// Cible d'un bot autonome : d'abord les monstres qui attaquent le groupe, sinon le plus proche des
/// éligibles, un écart de niveau coûtant 400 unités par niveau et un monstre de plus à affronter 700.
pub fn pick_autonomous(me: &SelfView, monsters: &[MonsterView], cfg: &BotConfig, blacklist: &[EntityId]) -> Option<EntityId> {
    let score = |m: &MonsterView| me.pos.dist2d(m.pos) + 400.0 * (m.level - me.level).unsigned_abs() as f64 + PACK_COST * m.pack.saturating_sub(1) as f64 - if m.aggro_party { 5000.0 } else { 0.0 } - if m.quest { 3000.0 } else { 0.0 };
    monsters.iter().filter(|m| eligible(me, m, cfg, blacklist)).min_by(|a, b| score(a).total_cmp(&score(b))).map(|m| m.id)
}

/// Cible d'un compagnon en défense : qui attaque le maître (le plus proche du maître), sinon la cible que le
/// maître attaque, si elle est un monstre vivant et attaquable.
pub fn pick_defensive(master: Option<&PlayerView>, monsters: &[MonsterView], blacklist: &[EntityId]) -> Option<EntityId> {
    let master = master?;
    if let Some(m) = monsters
        .iter()
        .filter(|m| m.alive && m.attackable && (m.aggro_master || m.aggro_party) && !blacklist.contains(&m.id))
        .min_by(|a, b| master.pos.dist2d(a.pos).total_cmp(&master.pos.dist2d(b.pos)))
    {
        return Some(m.id);
    }
    let t = master.attacking?;
    monsters.iter().find(|m| m.id == t && m.alive && m.attackable && !blacklist.contains(&m.id)).map(|m| m.id)
}

/// Cible d'un membre « dégâts » d'un groupe mené par un tank : comme en défense, mais la cible du chef seulement
/// quand elle s'en prend déjà à lui (le tank l'a engagée), pour ne pas lui voler l'attention du monstre.
pub fn pick_after_tank(master: Option<&PlayerView>, monsters: &[MonsterView], blacklist: &[EntityId]) -> Option<EntityId> {
    let t = pick_defensive(master, monsters, blacklist)?;
    monsters.iter().find(|m| m.id == t).filter(|m| m.aggro_master || m.aggro_party || m.aggro_me).map(|m| m.id)
}

/// Cible d'un tank de groupe : le monstre qui s'en prend à un membre du groupe, le plus proche (quel que soit son
/// niveau).
pub fn pick_protect(me: &SelfView, monsters: &[MonsterView], blacklist: &[EntityId]) -> Option<EntityId> {
    monsters
        .iter()
        .filter(|m| m.alive && m.attackable && m.aggro_party && !blacklist.contains(&m.id))
        .min_by(|a, b| me.pos.dist2d(a.pos).total_cmp(&me.pos.dist2d(b.pos)))
        .map(|m| m.id)
}

/// Cible d'un compagnon offensif : comme en défense, sinon un monstre éligible à moins de `leash` du maître.
pub fn pick_aggressive(me: &SelfView, master: Option<&PlayerView>, monsters: &[MonsterView], cfg: &BotConfig, blacklist: &[EntityId], leash: f64) -> Option<EntityId> {
    if let Some(t) = pick_defensive(master, monsters, blacklist) {
        return Some(t);
    }
    let anchor = master.map(|m| m.pos).unwrap_or(me.pos);
    monsters
        .iter()
        .filter(|m| eligible(me, m, cfg, blacklist) && anchor.dist2d(m.pos) <= leash)
        .min_by(|a, b| me.pos.dist2d(a.pos).total_cmp(&me.pos.dist2d(b.pos)))
        .map(|m| m.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Pos;

    fn mob(id: u32, x: f32, level: i32) -> MonsterView {
        MonsterView { id, pos: Pos::new(x, 0.0, 0.0), level, ..Default::default() }
    }

    #[test]
    fn roles_de_groupe() {
        let me = SelfView { level: 10, ..Default::default() };
        let master = PlayerView { id: 42, attacking: Some(1), ..Default::default() };
        // La cible du chef ne s'en prend pas encore à lui : les dégâts attendent ; engagée, ils frappent.
        let fresh = [mob(1, 500.0, 10)];
        assert_eq!(pick_defensive(Some(&master), &fresh, &[]), Some(1));
        assert_eq!(pick_after_tank(Some(&master), &fresh, &[]), None);
        let engaged = [MonsterView { aggro_master: true, ..mob(1, 500.0, 10) }];
        assert_eq!(pick_after_tank(Some(&master), &engaged, &[]), Some(1));
        // Tank : le monstre qui s'en prend à un membre, même d'un niveau qu'il n'aurait pas choisi.
        let mobs = [mob(1, 200.0, 10), MonsterView { aggro_party: true, ..mob(2, 2500.0, 2) }];
        assert_eq!(pick_protect(&me, &mobs, &[]), Some(2));
        assert_eq!(pick_protect(&me, &mobs[..1], &[]), None);
    }

    #[test]
    fn eligibilite_et_choix() {
        let cfg = BotConfig::default();
        let me = SelfView { level: 10, ..Default::default() };
        let mobs = vec![
            mob(1, 3000.0, 10),
            mob(2, 1000.0, 30),                                          // trop haut
            mob(3, 1500.0, 2),                                           // trop bas (10 - 6 = 4)
            MonsterView { aggro_others: true, ..mob(4, 500.0, 10) },     // pris par un autre joueur
            MonsterView { alive: false, ..mob(5, 100.0, 10) },           // mort
            MonsterView { attackable: false, ..mob(6, 100.0, 10) },      // pas attaquable
            mob(7, 2000.0, 12),
        ];
        assert!(eligible(&me, &mobs[0], &cfg, &[]));
        assert!(!eligible(&me, &mobs[1], &cfg, &[]) && !eligible(&me, &mobs[2], &cfg, &[]));
        assert!(!eligible(&me, &mobs[3], &cfg, &[]) && !eligible(&me, &mobs[4], &cfg, &[]) && !eligible(&me, &mobs[5], &cfg, &[]));
        // 7 : 2000 + 800 = 2800 < 3000 : préféré malgré l'écart de niveau.
        assert_eq!(pick_autonomous(&me, &mobs, &cfg, &[]), Some(7));
        assert_eq!(pick_autonomous(&me, &mobs, &cfg, &[7]), Some(1), "écarté : le suivant");
        // Un monstre qui attaque le groupe passe devant.
        let mut mobs2 = mobs.clone();
        mobs2[0].aggro_party = true;
        mobs2[0].aggro_others = true;
        assert_eq!(pick_autonomous(&me, &mobs2, &cfg, &[]), Some(1));
    }

    #[test]
    fn meutes_evitees() {
        let cfg = BotConfig { max_pack: 3, ..Default::default() };
        let me = SelfView { level: 10, attack_range: 100.0, ..Default::default() };
        let wild = |id: u32, x: f32| MonsterView { aggressive: 800.0, ..mob(id, x, 10) };
        // Quatre monstres agressifs serrés à 1500, un paisible seul à 3500.
        let mut mobs = vec![wild(1, 1500.0), wild(2, 1600.0), wild(3, 1700.0), wild(4, 1800.0), mob(5, 3500.0, 10)];
        set_packs(&me, &mut mobs);
        assert_eq!(mobs.iter().map(|m| m.pack).collect::<Vec<_>>(), vec![4, 4, 4, 4, 1]);
        assert_eq!(pick_autonomous(&me, &mobs, &cfg, &[]), Some(5), "la meute est trop nombreuse");
        // En groupe de deux, la meute est acceptée, mais le monstre seul reste moins coûteux (1500 + 2100 > 3500).
        let duo = SelfView { party: Some(crate::world::PartyView { leader: 0, members: vec![0, 9] }), ..me.clone() };
        assert!(eligible(&duo, &mobs[0], &cfg, &[]));
        assert_eq!(pick_autonomous(&duo, &mobs, &cfg, &[]), Some(5));
        // Sans limite : le coût suffit à préférer le monstre seul ; déjà engagé, un monstre reste une cible.
        assert!(eligible(&me, &mobs[0], &BotConfig { max_pack: 0, ..cfg.clone() }, &[]));
        mobs[0].aggro_me = true;
        assert!(eligible(&me, &mobs[0], &cfg, &[]));
        // Monstres qui n'attaquent pas d'eux-mêmes : pas de meute.
        let mut calm = vec![mob(1, 1500.0, 10), mob(2, 1500.0, 10)];
        set_packs(&me, &mut calm);
        assert_eq!(calm[0].pack, 1);
    }

    #[test]
    fn monstre_de_quete_trop_faible() {
        let cfg = BotConfig::default();
        let me = SelfView { level: 20, ..Default::default() };
        // Trop faible : écarté, sauf s'il est demandé par une quête ; trop fort : écarté même pour une quête.
        assert!(!eligible(&me, &mob(1, 100.0, 2), &cfg, &[]));
        assert!(eligible(&me, &MonsterView { quest: true, ..mob(1, 100.0, 2) }, &cfg, &[]));
        assert!(!eligible(&me, &MonsterView { quest: true, ..mob(2, 100.0, 40) }, &cfg, &[]));
        // Le monstre de quête passe devant un monstre ordinaire un peu plus proche.
        let mobs = vec![mob(3, 600.0, 20), MonsterView { quest: true, ..mob(4, 2000.0, 20) }];
        assert_eq!(pick_autonomous(&me, &mobs, &cfg, &[]), Some(4));
    }

    #[test]
    fn menaces() {
        let me = SelfView { level: 5, ..Default::default() };
        let mobs = vec![MonsterView { aggro_me: true, ..mob(1, 800.0, 7) }, MonsterView { aggro_me: true, hp: 10, ..mob(2, 800.0, 3) }, mob(3, 100.0, 5)];
        let t = assess(&me, &mobs);
        assert_eq!((t.count, t.max_level, t.nearest), (2, 7, 800.0));
        assert_eq!(most_threatening(&me, &mobs, &[]), Some(2), "même distance : le plus faible");
        assert_eq!(assess(&me, &[]).count, 0);
    }

    #[test]
    fn compagnon() {
        let cfg = BotConfig::default();
        let me = SelfView { level: 10, pos: Pos::new(0.0, 0.0, 0.0), ..Default::default() };
        let master = PlayerView { id: 42, pos: Pos::new(1000.0, 0.0, 0.0), attacking: Some(9), ..Default::default() };
        let mobs = vec![mob(9, 1200.0, 10), MonsterView { aggro_master: true, ..mob(8, 2000.0, 10) }, mob(7, 1300.0, 10)];
        assert_eq!(pick_defensive(Some(&master), &mobs, &[]), Some(8), "qui attaque le maître d'abord");
        let calm: Vec<MonsterView> = mobs.iter().cloned().map(|mut m| { m.aggro_master = false; m }).collect();
        assert_eq!(pick_defensive(Some(&master), &calm, &[]), Some(9), "sinon la cible du maître");
        assert_eq!(pick_defensive(None, &mobs, &[]), None);
        let idle = PlayerView { attacking: None, ..master.clone() };
        assert_eq!(pick_defensive(Some(&idle), &calm, &[]), None);
        assert_eq!(pick_aggressive(&me, Some(&idle), &calm, &cfg, &[], 1500.0), Some(9), "offensif : le plus proche du bot près du maître");
        assert_eq!(pick_aggressive(&me, Some(&idle), &calm, &cfg, &[], 100.0), None, "rien dans la laisse");
    }
}
