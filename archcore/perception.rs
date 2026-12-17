//! État du monde → [`Perception`] du moteur. Tout vient de `WorldState` et de `WorldCtx` : positions que le
//! serveur tient, agresseurs réels des monstres, objets au sol et leur propriétaire, compétences apprises
//! avec les valeurs de SKILL_CONST.

use crate::world::{effects, skills, WorldCtx, WorldState};
use archbot::world::{ActiveEffect, GroundItemView, MonsterView, PartyView, Perception, PlayerView, Pos, SelfView, SkillView, Terrain};
use archbot::{BotConfig, ClassKind};
use archcore_net::Vec3;
use std::time::Instant;

/// Terrain du serveur : carte des segments (sol infranchissable, hauteur) et régions sûres.
pub struct MapTerrain<'a> {
    pub ctx: &'a WorldCtx,
    /// Endroits gardés par des monstres qui attaquent d'eux-mêmes (aucun sans `ArchBot.HuntingGrounds`).
    pub threats: Option<std::sync::Arc<super::grounds::Threats>>,
}

impl Terrain for MapTerrain<'_> {
    fn is_blocked(&self, x: f64, z: f64) -> bool {
        self.ctx.map.is_blocked(x, z)
    }
    fn height(&self, x: f64, z: f64) -> Option<f32> {
        self.ctx.map.height(x, z)
    }
    fn is_safe(&self, x: f64, z: f64) -> bool {
        self.ctx.map.region(x, z).is_some_and(|r| self.ctx.regions.is_safe(r))
    }
    fn threatened(&self, x: f64, z: f64, level: i32, above: i32) -> bool {
        self.threats.as_ref().is_some_and(|t| t.at(x, z, level, above))
    }
    fn cell_size(&self) -> f64 {
        crate::world::map::SEGMENT_SIZE
    }
}

pub fn to_pos(v: Vec3) -> Pos {
    Pos::new(v.x, v.y, v.z)
}

pub fn to_vec3(p: Pos) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

/// Potions de vie et de mana de l'inventaire ordinaire (exemplaires).
pub fn potions(ctx: &WorldCtx, p: &crate::world::Player) -> (u32, u32) {
    let (mut hp, mut mp) = (0u32, 0u32);
    for it in p.inventory.items.values() {
        if let Some(potion) = ctx.catalog.get(it.tid).and_then(|d| d.potion) {
            if potion.hp > 0 {
                hp += it.count.max(0) as u32;
            } else if potion.mp > 0 {
                mp += it.count.max(0) as u32;
            }
        }
    }
    (hp, mp)
}

/// Expérience du personnage en 64 bits (`characters.exp` BIGINT, courbe `level_exp` d'ArchCore, `needed[n]` pour passer
/// le niveau n) : (pour le niveau suivant, cumul depuis le niveau 1). Le cumul sert au moteur à compter les gains d'un
/// tour à l'autre, montées de niveau comprises.
pub fn experience(needed: &[u64], level: i32, exp: u64) -> (u64, u64) {
    let level = level.max(1) as usize;
    let next = needed.get(level).copied().unwrap_or(0);
    let before: u64 = needed.iter().take(level).skip(1).fold(0u64, |a, n| a.saturating_add(*n));
    (next, before.saturating_add(exp))
}

/// Effets durables portés (les passives exceptées), avec leur famille.
fn effects(p: &crate::world::Player) -> Vec<ActiveEffect> {
    p.skills.effects.iter().filter(|e| e.ends_at.is_some()).map(|e| ActiveEffect { tid: e.tid, family: e.classify.0 }).collect()
}

/// Joueurs en vue à qui une purge de ces sortes (`effects::dispel`) retirerait un affaiblissement sans leur ôter de
/// renforcement.
fn cured_by(ctx: &WorldCtx, st: &WorldState, seen: &[PlayerView], kinds: u64) -> Vec<u32> {
    let cured = |p: &crate::world::Player| {
        let mut gone = p.skills.effects.iter().map(|e| (e, skills::hostile(&ctx.skills, e))).filter(|(e, h)| effects::dispels(e, kinds, *h)).map(|(_, h)| h).peekable();
        gone.peek().is_some() && gone.all(|h| h)
    };
    seen.iter().filter(|v| !v.dead && st.by_cid.get(&v.id).and_then(|s| st.players.get(s)).is_some_and(cured)).map(|v| v.id).collect()
}

/// Renforcement : compétence amie (elle ne frappe pas d'ennemi) qui laisse un effet durable et réel (modificateurs,
/// états, purge répétée), sans soin, invocation, résurrection, zone au sol, transformation ni affaiblissement. Un sort
/// à durée sans rien de tout cela (Invincible State, 20 s, aucune colonne d'effet) ne pose qu'une icône : écarté.
fn buff(t: &skills::SkillTemplate, lv: &skills::SkillLevel) -> bool {
    let real = lv.mods != Default::default() || lv.status != 0 || lv.purge_every_ms.is_some();
    real && !t.hits_foes() && lv.leaves_effect(lv.status) && lv.heal.is_empty() && !lv.debuff && lv.summons_tid == 0 && !t.resurrection && t.at_field == 0 && !t.ground_guild() && t.transform_target == 0
}

/// Perception du bot `sid` ; `None` s'il n'est plus en jeu. `home` : point d'ancrage ; `master` : CID du maître
/// d'un compagnon.
pub fn build<'a>(ctx: &'a WorldCtx, st: &WorldState, sid: u32, home: Pos, master: Option<u32>, cfg: &BotConfig, now: Instant, terrain: &'a MapTerrain<'a>) -> Option<Perception<'a>> {
    let p = st.players.get(&sid).filter(|p| p.in_game)?;
    let cid = p.ch.id;
    let pos = p.ch.pos();
    let (hp_potions, mp_potions) = potions(ctx, p);
    let party = st.parties.party_of(cid).map(|pt| PartyView { leader: pt.members[0], members: pt.members.clone() });
    let party_members: Vec<u32> = party.as_ref().map(|pt| pt.members.clone()).unwrap_or_default();
    let f = &p.factors;
    let (exp_next, exp_total) = experience(&ctx.level_exp, p.ch.level, p.ch.exp);
    let (gear_condition, repair_cost) = super::repairs::condition(ctx, p);
    let me = SelfView {
        id: cid,
        name: p.ch.name.clone(),
        pos: to_pos(pos),
        dest: p.dest.map(to_pos),
        hp: f.point[crate::character::POINT_HP],
        hp_max: f.point_max[0],
        mp: f.point[1],
        mp_max: f.point_max[1],
        level: p.ch.level,
        exp: p.ch.exp,
        exp_next,
        exp_total,
        dead: p.dead,
        invincible: p.invincible_until.is_some_and(|t| now < t),
        in_combat: now < p.timers.combat_until,
        attacking: p.attack.map(|a| a.target),
        casting: p.skills.cast.is_some(),
        class: ClassKind::from_archlord(f.ftype[2]),
        attack_range: f.attack[0].max(50) as f64,
        run_speed: f.status[9].max(1) as f64 / 10.0,
        hp_potions,
        mp_potions,
        ammo: crate::world::ammo::needed(ctx, p).map(|(tid, _)| crate::world::ammo::count(&p.inventory, tid).clamp(0, u32::MAX as i64) as u32),
        free_slots: p.inventory.free_count() as u32,
        party,
        home,
        money: p.ch.money,
        skill_points: f.dirt[skills::DIRT_SKILL_POINT],
        junk_items: super::merchant::junk(ctx, st, sid).len() as u32,
        effects: effects(p),
        gear_condition,
        repair_cost,
    };
    let mut out = Perception::new(now, me, terrain);
    // Monstres dont une quête en cours a encore besoin (le bot les choisit de préférence).
    let wanted = if cfg.quests { super::quests::wanted_by(ctx, p) } else { Default::default() };
    // Monstres visibles (vivants ou cadavres) à portée de perception, avec leurs agresseurs réels.
    for m in st.monsters.near(pos, cfg.scan_radius).filter(|m| m.is_visible()) {
        let (mut aggro_me, mut aggro_master, mut aggro_party, mut aggro_others) = (false, false, false, false);
        for a in &m.aggro {
            if a.cid == cid {
                aggro_me = true;
            } else if Some(a.cid) == master {
                aggro_master = true;
            } else if party_members.contains(&a.cid) {
                aggro_party = true;
            } else {
                aggro_others = true;
            }
        }
        out.monsters.push(MonsterView {
            id: m.cid,
            pos: to_pos(m.pos),
            level: m.level as i32,
            hp: m.hp,
            hp_max: m.max_hp,
            alive: m.is_alive(),
            attackable: st.monsters.attackable(m),
            aggro_me,
            aggro_master,
            aggro_party,
            aggro_others,
            hit_range: st.monsters.stats_for(m).hit_range as f64,
            quest: wanted.contains(&m.tid),
            aggressive: st.monsters.ai_of(m.cid).and_then(|a| a.preemptive.as_ref()).filter(|a| a.allows(p.ch.level)).map(|a| a.range).unwrap_or(0.0),
            pack: 1,
        });
    }
    archbot::combat::targeting::set_packs(&out.me, &mut out.monsters);
    // Joueurs (vrais et bots) à portée ; le maître à toute distance.
    let far = cfg.far_from_players_units;
    let mut real_player_near = false;
    for (osid, o) in st.players.iter().filter(|(osid, o)| **osid != sid && o.in_game) {
        let d = crate::world::combat::dist2d(o.ch.pos(), pos);
        if !o.sess.is_detached() && d <= far {
            real_player_near = true;
        }
        let view = PlayerView {
            id: o.ch.id,
            name: o.ch.name.clone(),
            pos: to_pos(o.ch.pos()),
            level: o.ch.level,
            dead: o.dead,
            attacking: o.attack.map(|a| a.target),
            is_bot: o.sess.is_detached(),
            hp: o.factors.point[crate::character::POINT_HP],
            hp_max: o.factors.point_max[0],
            effects: effects(o),
        };
        if Some(o.ch.id) == master {
            out.master = Some(view.clone());
        }
        if d <= cfg.scan_radius {
            out.players.push(view);
        }
        let _ = osid;
    }
    out.real_player_near = real_player_near;
    // Objets au sol : à portée, avec le droit de les ramasser maintenant.
    for g in st.ground.items.values() {
        if crate::world::combat::dist2d(g.pos, pos) <= cfg.scan_radius {
            out.items.push(GroundItemView { id: g.iid, pos: to_pos(g.pos), mine: !g.owner.is_some_and(|o| o != cid) || now >= g.owner_until, gold: g.tid == crate::world::loot::GOLD_TID });
        }
    }
    // Compétences actives connues, avec les valeurs de leur niveau.
    for o in &p.skills.list {
        let Some(t) = ctx.skills.get(o.tid) else { continue };
        if t.auto_attack || t.nature().passive || t.is_product() || t.is_evolution() || t.archlord_only() || t.is_mutation() {
            continue;
        }
        // Arme ou bouclier exigé que le bot ne tient pas (Dual Slash, Dual Shot…) : le serveur refuserait chaque
        // lancement (requirement.rs) ; la compétence n'est pas proposée au moteur.
        if !t.is_product() && t.requirement != 0 && !crate::world::requirement::met(t.requirement, p.skills.held) {
            continue;
        }
        let Some(lv) = t.level(o.level) else { continue };
        out.skills.push(SkillView {
            id: o.id,
            tid: o.tid,
            name: t.name.clone(),
            level: o.level,
            offensive: t.offensive(),
            heals: !lv.heal.is_empty(),
            on_self: t.on_self(),
            on_friend: t.on_friend(),
            cures: if t.on_friend() && lv.dispel != 0 { cured_by(ctx, st, &out.players, lv.dispel) } else { Vec::new() },
            party: t.party(),
            buff: buff(t, lv),
            area: lv.area_r,
            duration_ms: lv.duration_ms,
            family: lv.classify.0,
            needs_target: t.needs_target(),
            ready: o.ready_at.is_none_or(|r| now >= r),
            range: lv.range,
            cost_mp: lv.cost_mp,
            cast_ms: lv.cast_ms,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::experience;

    #[test]
    fn renforcement_reel_ou_sort_vide() {
        use crate::world::skills::{SkillLevel, SkillTemplate};
        // Invincible State : sur soi (target 100, zone 1), 20 s, aucune colonne d'effet : écarté.
        let t = SkillTemplate { target: 100, range_code: 1, ..Default::default() };
        let empty = SkillLevel { duration_ms: 20_000, ..Default::default() };
        assert!(!super::buff(&t, &empty));
        // Speed Attack : +18 % de vitesse d'attaque pendant 264 s.
        let mut speed = SkillLevel { duration_ms: 264_000, ..Default::default() };
        speed.mods.atk_speed_pct = 18.0;
        assert!(super::buff(&t, &speed));
        // Offensive : jamais un renforcement.
        assert!(!super::buff(&SkillTemplate { target: 1, range_code: 1, ..Default::default() }, &speed));
    }

    #[test]
    fn experience_cumulee_en_64_bits() {
        // needed[n] : expérience pour passer le niveau n (indice 0 inutilisé), valeurs au-delà de 2³².
        let needed = [0u64, 100, 200, 5_000_000_000, 7_000_000_000];
        assert_eq!(experience(&needed, 1, 50), (100, 50));
        assert_eq!(experience(&needed, 3, 10), (5_000_000_000, 310));
        assert_eq!(experience(&needed, 4, 4_294_967_296), (7_000_000_000, 5_000_000_300 + 4_294_967_296));
        // Niveau maximal (ou courbe plus courte) : rien au-delà.
        assert_eq!(experience(&needed, 5, 1), (0, 12_000_000_301));
    }
}
