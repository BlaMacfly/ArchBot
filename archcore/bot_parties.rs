//! Groupes de bots : des bots autonomes proches et de niveaux voisins forment un groupe d'ArchCore. Le chef reste
//! autonome (chasse, courses, quêtes ; pas de portail, que les autres ne pourraient pas suivre) ; les autres deviennent
//! ses compagnons (posture défensive : ils le suivent, le défendent et frappent sa cible ; soins et renforcements du
//! groupe). Le groupe se dissout au bout de `BotPartyMinutes`, quand le chef s'en va, ou membre par membre quand l'un
//! n'a plus de potions ni de place dans son sac ou perd le chef de vue ; un bot qui sort d'un groupe reste seul aussi
//! longtemps avant d'être groupé de nouveau.
//!
//! Rôles (`archbot::party::Role`) : le chef prend celui de sa classe (un tank protège les membres) ; le premier membre
//! qui sait soigner un allié devient le soigneur du groupe (un peu en retrait, soigne dès 80 %, garde son mana) ; les
//! autres font les dégâts (derrière un tank, sur la cible du chef une fois qu'il l'a engagée).
//!
//! Invitation et acceptation passent par la gestion de groupe d'ArchCore (`party::on_management`) : régions sans
//! groupes, écart de niveaux, options de refus et taille du groupe restent les siennes.

use super::manager::Manager;
use super::perception::{potions, to_pos};
use crate::info;
use crate::world::{party, WorldCtx, WorldState};
use archbot::party::{form_parties, role_of, PartyCandidate, Role};
use archbot::world::ClassKind;
use archcore_net::{build_packet, decode_packet, Fields};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Distance au plus entre le premier choisi et les autres membres d'un groupe.
const PARTY_RADIUS: f64 = 5000.0;
/// Écart de niveaux au plus dans un groupe.
const LEVEL_GAP: i32 = 3;
/// Entre deux révisions des groupes.
const CHECK_EVERY: Duration = Duration::from_secs(30);
/// Un bot dont la session se termine dans moins que cela n'est pas groupé.
const SESSION_MARGIN: Duration = Duration::from_secs(600);

/// Un groupe de bots : chef et compagnons (sessions), fin prévue.
#[derive(Clone, Debug)]
pub struct BotParty {
    pub leader: u32,
    pub leader_name: String,
    pub followers: Vec<u32>,
    pub until: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct BotParties {
    pub list: Vec<BotParty>,
    /// Bots sortis d'un groupe : pas regroupés avant cet instant.
    rest: HashMap<u32, Instant>,
    next_check: Option<Instant>,
}

impl BotParties {
    /// Le bot `sid` mène un groupe de bots.
    pub fn leads(&self, sid: u32) -> bool {
        self.list.iter().any(|p| p.leader == sid)
    }

    /// Le bot `sid` suit le chef d'un groupe de bots (compagnon d'un bot, et non d'un joueur).
    pub fn follows(&self, sid: u32) -> bool {
        self.list.iter().any(|p| p.followers.contains(&sid))
    }
}

/// Le personnage connaît un soin qui peut viser un allié (sur un ami, ou de groupe).
fn heals_others(ctx: &WorldCtx, p: &crate::world::Player) -> bool {
    p.skills.list.iter().any(|o| ctx.skills.get(o.tid).is_some_and(|t| (t.on_friend() || t.party()) && t.level(o.level).is_some_and(|lv| !lv.heal.is_empty())))
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Tank => "tank",
        Role::Damage => "dégâts",
        Role::Support => "soigneur",
    }
}

fn invite_packet(op: i64, target: u32) -> anyhow::Result<archcore_net::Packet> {
    let s = &archcore_net::schema::PARTY_MANAGEMENT;
    Ok(decode_packet(s, &build_packet(s, &Fields::new(s).with(0, op).with(2, target)))?)
}

/// Le bot `sid` quitte son groupe de bots : redevient autonome là où il est, sort du groupe d'ArchCore, se repose.
fn release(m: &mut Manager, st: &mut WorldState, sid: u32, now: Instant, rest: Duration) {
    if let Some(e) = m.bots.get_mut(&sid) {
        if e.brain.is_companion() {
            e.brain.dismiss(now);
        }
        e.brain.set_party_role(None, false);
        if let Some(p) = st.players.get(&sid) {
            e.home = to_pos(p.ch.pos());
        }
    }
    if let Some(cid) = st.players.get(&sid).map(|p| p.ch.id) {
        if st.parties.of.contains_key(&cid) {
            party::remove_member(st, cid);
        }
    }
    m.bot_parties.rest.insert(sid, now + rest);
}

/// Révision des groupes (toutes les 30 s) : fins, départs, puis nouveaux groupes.
pub fn update(ctx: &WorldCtx, st: &mut WorldState, m: &mut Manager, now: Instant) {
    if !m.cfg.bot_parties || !m.cfg.autonomous {
        // Désactivés en cours de route : tout groupe se dissout.
        if !m.bot_parties.list.is_empty() {
            let all: Vec<BotParty> = std::mem::take(&mut m.bot_parties.list);
            for p in all {
                for s in p.followers.iter().chain(std::iter::once(&p.leader)) {
                    release(m, st, *s, now, Duration::ZERO);
                }
                m.metrics.bot_parties_ended += 1;
            }
        }
        return;
    }
    if m.bot_parties.next_check.is_some_and(|t| now < t) {
        return;
    }
    m.bot_parties.next_check = Some(now + CHECK_EVERY);
    let rest = Duration::from_secs(m.cfg.bot_party_minutes as u64 * 60);
    m.bot_parties.rest.retain(|_, t| now < *t);
    // Fins et départs.
    let parties = std::mem::take(&mut m.bot_parties.list);
    let mut kept = Vec::new();
    for mut pt in parties {
        let leader_here = m.bots.get(&pt.leader).is_some_and(|e| !e.brain.is_companion()) && st.players.get(&pt.leader).is_some_and(|p| p.in_game);
        let leader_pos = st.players.get(&pt.leader).map(|p| to_pos(p.ch.pos()));
        let leader_cid = st.players.get(&pt.leader).map(|p| p.ch.id);
        let mut gone = Vec::new();
        for &f in &pt.followers {
            let Some(p) = st.players.get(&f).filter(|p| p.in_game) else {
                gone.push((f, "absent"));
                continue;
            };
            let still = m.bots.get(&f).and_then(|e| e.brain.companion()).is_some_and(|c| Some(c.master) == leader_cid);
            let hp = potions(ctx, p).0;
            // Course en ville (marchand, réparateur) : elle l'éloigne du chef, puis il le rejoint ; elle remplit aussi
            // ses potions et vide son sac. Elle finit d'elle-même (3 min au plus, ou si le chef s'en va).
            let on_errand = m.bots.get(&f).is_some_and(|e| e.brain.errand().is_some());
            let far = m.cfg.scan_radius.max(archbot::ai::brain::COMPANION_SHOP_RANGE * 2.0);
            let reason = if !still {
                Some("plus compagnon du chef")
            } else if on_errand {
                None
            } else if leader_pos.is_none_or(|l| l.dist2d(to_pos(p.ch.pos())) > far) && !p.dead {
                Some("chef hors de vue")
            } else if m.cfg.shopping && m.cfg.potion_stock > 0 && hp <= m.cfg.potion_stock / 4 {
                Some("plus de potions")
            } else if p.inventory.free_count() <= 1 {
                Some("sac plein")
            } else {
                None
            };
            if let Some(r) = reason {
                gone.push((f, r));
            }
        }
        // Rien à chasser à pied pour le chef, et il ne prend pas de portail : chacun part de son côté.
        let lost = m.bots.get(&pt.leader).is_some_and(|e| e.lost);
        let ending = !leader_here || lost || now >= pt.until || gone.len() >= pt.followers.len();
        for (f, why) in &gone {
            info!("[archbot] {} quitte le groupe de {} ({why})", m.bots.get(f).map(|e| e.name.as_str()).unwrap_or("?"), pt.leader_name);
            release(m, st, *f, now, rest);
        }
        pt.followers.retain(|f| !gone.iter().any(|(g, _)| g == f));
        if ending {
            info!("[archbot] groupe de {} dissous ({})", pt.leader_name, if !leader_here { "chef parti" } else if lost { "aucun terrain de chasse à pied" } else if now >= pt.until { "durée écoulée" } else { "plus de compagnons" });
            for f in pt.followers.clone() {
                release(m, st, f, now, rest);
            }
            release(m, st, pt.leader, now, rest);
            m.metrics.bot_parties_ended += 1;
        } else {
            kept.push(pt);
        }
    }
    m.bot_parties.list = kept;
    // Nouveaux groupes parmi les bots autonomes libres.
    let busy: Vec<u32> = m.bot_parties.list.iter().flat_map(|p| p.followers.iter().copied().chain(std::iter::once(p.leader))).collect();
    let mut sids: Vec<u32> = m.bots.keys().copied().collect();
    sids.sort_unstable();
    let free: Vec<(u32, PartyCandidate)> = sids
        .into_iter()
        .filter(|s| !busy.contains(s) && !m.bot_parties.rest.contains_key(s))
        .filter_map(|s| {
            let e = m.bots.get(&s)?;
            if e.lost || e.brain.is_companion() || e.brain.busy() || e.session_end.is_some_and(|t| t <= now + SESSION_MARGIN) {
                return None;
            }
            let p = st.players.get(&s).filter(|p| p.in_game && !p.dead && now >= p.timers.combat_until)?;
            if st.parties.of.contains_key(&p.ch.id) {
                return None;
            }
            Some((s, PartyCandidate { level: p.ch.level, pos: to_pos(p.ch.pos()), class: ClassKind::from_archlord(p.factors.ftype[2]) }))
        })
        .collect();
    let cands: Vec<PartyCandidate> = free.iter().map(|(_, c)| *c).collect();
    for group in form_parties(&cands, m.cfg.bot_party_size as usize, PARTY_RADIUS, LEVEL_GAP) {
        let leader = free[group[0]].0;
        let Some((leader_cid, leader_name)) = st.players.get(&leader).map(|p| (p.ch.id, p.ch.name.clone())) else { continue };
        let others: Vec<u32> = group[1..].iter().map(|&i| free[i].0).collect();
        let mut joined = Vec::new();
        for &f in &others {
            let Some(cid) = st.players.get(&f).map(|p| p.ch.id) else { continue };
            if let Ok(p) = invite_packet(party::mgmt::INVITE, cid) {
                party::on_management(ctx, st, leader, &p);
            }
            if let Ok(p) = invite_packet(party::mgmt::INVITE_ACCEPT, leader_cid) {
                party::on_management(ctx, st, f, &p);
            }
            if st.parties.same(leader_cid, cid) {
                joined.push(f);
            } else {
                // Refusé par ArchCore (région sans groupes, écart de niveaux…) : invitation retirée.
                if let Some(l) = st.parties.invitations.get_mut(&leader_cid) {
                    l.retain(|t| *t != cid);
                }
            }
        }
        if joined.is_empty() {
            m.bot_parties.rest.insert(leader, now + CHECK_EVERY * 10);
            continue;
        }
        let follow = m.cfg.follow_distance;
        let leader_role = role_of(free[group[0]].1.class);
        let leader_tank = leader_role == Role::Tank;
        if let Some(e) = m.bots.get_mut(&leader) {
            e.brain.set_party_role(Some(leader_role), leader_tank);
        }
        let mut healer = false;
        let mut names = Vec::new();
        for (i, &f) in joined.iter().enumerate() {
            let role = if !healer && st.players.get(&f).is_some_and(|p| heals_others(ctx, p)) {
                healer = true;
                Role::Support
            } else {
                Role::Damage
            };
            if let Some(e) = m.bots.get_mut(&f) {
                // Le soigneur se tient un peu plus loin du chef.
                let d = if role == Role::Support { follow * 1.6 } else { follow };
                e.brain.hire(leader_cid, &leader_name, d, (i, joined.len()), now);
                e.brain.set_party_role(Some(role), leader_tank);
                names.push(format!("{} ({})", e.name, role_name(role)));
            }
        }
        let lv = st.players.get(&leader).map(|p| p.ch.level).unwrap_or(0);
        info!("[archbot] groupe de bots : {leader_name} (niveau {lv}, {}) mène {}", role_name(leader_role), names.join(", "));
        m.bot_parties.list.push(BotParty { leader, leader_name, followers: joined, until: now + rest });
        m.metrics.bot_parties_formed += 1;
    }
}

/// Le bot `sid` sort du jeu : il quitte son groupe de bots (le reste du groupe est revu au prochain passage).
pub fn forget(m: &mut Manager, sid: u32) {
    for p in &mut m.bot_parties.list {
        p.followers.retain(|f| *f != sid);
    }
    m.bot_parties.rest.remove(&sid);
}
