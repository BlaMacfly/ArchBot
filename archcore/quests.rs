//! Quêtes de chasse : celles qu'un bot sait remplir, les PNJ qui les donnent et les reprennent, et le passage chez eux.
//!
//! Une quête convient à un bot si elle ne demande que de tuer des monstres (`Complete_Monster`) et, au plus, de
//! rapporter un objet qu'ils laissent (`DropItem`), chaque monstre demandé apparaissant quelque part ; ou si c'est une
//! quête de messager : rien à tuer ni à réunir, sinon l'objet remis au départ (`Quest_TransItem`), à rendre au PNJ qui
//! la reprend. Pas de ramassage sur des objets du monde, pas d'objet à trouver ailleurs. Le passage rejoue les
//! paquets du client : fenêtre des quêtes du PNJ (AGPMEVENTQUEST op 0), puis prise (AGPMQUEST op 0), remise (op 2,
//! première récompense au choix s'il y en a) ou abandon (op 6). Niveau, race, classe, quête précédente, journal,
//! portée du PNJ, objectifs et place dans le sac restent ceux de `world/quests.rs`.

use super::merchant::approach;
use super::perception::to_pos;
use crate::info;
use crate::world::npcs::event_function;
use crate::world::quests::{self as q, QuestTemplate};
use crate::world::{Player, World, WorldCtx, WorldState};
use archbot::world::{Pos, QuestOffer, QuestView};
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, build_packet, decode_packet, Fields};
use std::collections::{HashMap, HashSet};

/// Distance au plus entre le PNJ qui donne une quête et un point d'apparition de chaque monstre demandé.
const QUEST_AREA: f64 = 30_000.0;

/// Un PNJ qui donne et reprend des quêtes : où l'aborder, son groupe de quêtes.
#[derive(Clone, Debug)]
pub struct Giver {
    pub pos: Pos,
    pub group: u32,
}

#[derive(Clone, Debug, Default)]
pub struct QuestBoard {
    pub givers: Vec<Giver>,
    /// Points d'apparition (position, niveau) par modèle de monstre.
    pub spawns: HashMap<u32, Vec<(Pos, i32)>>,
    /// Quêtes de chasse qu'un bot sait remplir.
    pub suitable: HashSet<u32>,
}

/// Monstres dont une quête a encore besoin : ceux à tuer pas encore au compte, et ceux qui laissent un objet pas
/// encore réuni (`held` : exemplaires détenus d'un objet).
pub fn wanted_monsters(t: &QuestTemplate, a: &q::ActiveQuest, held: impl Fn(u32) -> i64) -> Vec<u32> {
    let killed = [a.count_a, a.count_b];
    let mut out: Vec<u32> = t.hunts.iter().zip(killed).filter_map(|(h, k)| h.filter(|h| k < h.count).map(|h| h.monster)).collect();
    for d in &t.drops {
        if held(d.item) < d.count && !out.contains(&d.monster) {
            out.push(d.monster);
        }
    }
    if let Some((item, n)) = t.item {
        if held(item) < n {
            out.extend(t.drops.iter().filter(|d| d.item == item).map(|d| d.monster).filter(|m| !out.contains(m)).collect::<Vec<_>>());
        }
    }
    out
}

/// Exemplaires de l'objet `tid` dans le sac.
fn held(p: &Player, tid: u32) -> i64 {
    p.inventory.items.values().filter(|i| i.tid == tid).map(|i| i.count).sum()
}

/// La quête ne demande que de la chasse (voir l'en-tête).
pub fn hunting_only(t: &QuestTemplate) -> bool {
    let hunts = t.hunts.iter().any(|h| h.is_some());
    let gathers = t.gathers.iter().any(|g| g.is_some());
    let item_ok = t.item.is_none_or(|(item, _)| t.drops.iter().any(|d| d.item == item));
    hunts && !gathers && item_ok && t.trans_item.is_none()
}

/// Quête de messager : rien à tuer ni à ramasser ; objet à rendre, s'il y en a un, remis à la prise (au moins autant).
pub fn messenger(t: &QuestTemplate) -> bool {
    let hunts = t.hunts.iter().any(|h| h.is_some());
    let gathers = t.gathers.iter().any(|g| g.is_some());
    let item_ok = t.item.is_none_or(|(item, n)| t.trans_item.is_some_and(|(given, m)| given == item && m >= n));
    !hunts && !gathers && t.drops.is_empty() && item_ok
}

impl QuestBoard {
    pub fn build(ctx: &WorldCtx, st: &WorldState) -> Self {
        let mut spawns: HashMap<u32, Vec<(Pos, i32)>> = HashMap::new();
        for m in st.monsters.monsters.iter().filter(|m| m.owner.is_none() && m.spawn_id != 0 && st.monsters.attackable(m)) {
            spawns.entry(m.tid).or_default().push((to_pos(m.home), m.level as i32));
        }
        let mut givers = Vec::new();
        let mut suitable = HashSet::new();
        for npc in &ctx.npcs.npcs {
            let Some(ev) = npc.events.iter().find(|e| e.function == event_function::QUEST) else { continue };
            let Some(group) = ev.param("QuestGroupID").and_then(|g| g.trim().parse::<u32>().ok()) else { continue };
            let Some((give, _)) = ctx.quests.group(group) else { continue };
            let Some(pos) = approach(ctx, npc) else { continue };
            for tid in give {
                if let Some(t) = ctx.quests.get(*tid).filter(|t| hunting_only(t) || messenger(t)) {
                    if t.hunts.iter().flatten().all(|h| spawns.contains_key(&h.monster)) {
                        suitable.insert(*tid);
                    }
                }
            }
            givers.push(Giver { pos, group });
        }
        QuestBoard { givers, spawns, suitable }
    }

    /// Point d'apparition du monstre `tid` le plus proche de `from`.
    fn nearest_spawn(&self, tid: u32, from: Pos) -> Option<(Pos, i32)> {
        self.spawns.get(&tid)?.iter().copied().min_by(|a, b| a.0.dist2d(from).total_cmp(&b.0.dist2d(from)))
    }

    /// Quêtes de chasse en cours du personnage : objectifs remplis, PNJ le plus proche qui la reprend, coin le plus
    /// proche où chasser ce qu'il reste.
    pub fn views(&self, ctx: &WorldCtx, p: &Player) -> Vec<QuestView> {
        let from = to_pos(p.ch.pos());
        p.quests
            .active
            .iter()
            .filter(|a| self.suitable.contains(&a.tid))
            .filter_map(|a| {
                let t = ctx.quests.get(a.tid)?;
                let done = t.objectives_met(a, |i| held(p, i));
                let turn_in = self
                    .givers
                    .iter()
                    .filter(|g| ctx.quests.group(g.group).is_some_and(|(_, confirm)| confirm.contains(&a.tid)))
                    .map(|g| g.pos)
                    .min_by(|x, y| x.dist2d(from).total_cmp(&y.dist2d(from)));
                let area = wanted_monsters(t, a, |i| held(p, i))
                    .into_iter()
                    .filter_map(|m| self.nearest_spawn(m, from))
                    .map(|(pos, _)| pos)
                    .min_by(|x, y| x.dist2d(from).total_cmp(&y.dist2d(from)));
                Some(QuestView { id: a.tid, done, turn_in, area })
            })
            .collect()
    }

    /// Quête à proposer au personnage : chez le PNJ le plus proche (à `max` unités au plus) qui en donne une qu'il peut
    /// prendre ; pour une quête de chasse, chaque monstre apparaît à `QUEST_AREA` au plus du PNJ et n'a pas plus de
    /// `above` niveaux de plus que lui (plus faible, il compte : début d'une suite de quêtes) ; pour une quête de
    /// messager, un PNJ qui la reprend est à `max` au plus de celui qui la donne. À ce PNJ, la quête la plus proche à
    /// remplir (messager d'abord).
    pub fn offer(&self, ctx: &WorldCtx, p: &Player, max: f64, above: i32) -> Option<QuestOffer> {
        let from = to_pos(p.ch.pos());
        let (level, race, class) = (p.ch.level, p.factors.ftype[0] as i64, p.factors.ftype[2] as i64);
        let mut near: Vec<&Giver> = self.givers.iter().filter(|g| g.pos.dist2d(from) <= max).collect();
        near.sort_by(|a, b| a.pos.dist2d(from).total_cmp(&b.pos.dist2d(from)));
        for g in near {
            let Some((give, _)) = ctx.quests.group(g.group) else { continue };
            let best = give
                .iter()
                .filter(|tid| self.suitable.contains(tid))
                .filter_map(|tid| ctx.quests.get(*tid))
                .filter(|t| t.refusal(level, race, class, &p.quests).is_none())
                .filter_map(|t| {
                    if messenger(t) {
                        let confirm = self.givers.iter().filter(|c| ctx.quests.group(c.group).is_some_and(|(_, confirm)| confirm.contains(&t.tid)));
                        return confirm.map(|c| c.pos.dist2d(g.pos)).filter(|d| *d <= max).min_by(|a, b| a.total_cmp(b)).map(|d| (d, t.tid));
                    }
                    let mut far = 0.0f64;
                    for h in t.hunts.iter().flatten() {
                        let (at, lv) = self.nearest_spawn(h.monster, g.pos)?;
                        let d = at.dist2d(g.pos);
                        if d > QUEST_AREA || lv > level + above {
                            return None;
                        }
                        far = far.max(d);
                    }
                    Some((far, t.tid))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, id)) = best {
                return Some(QuestOffer { id, giver: g.pos });
            }
        }
        None
    }
}

/// Modèles des monstres dont les quêtes en cours du personnage ont encore besoin.
pub fn wanted_by(ctx: &WorldCtx, p: &Player) -> HashSet<u32> {
    p.quests.active.iter().filter_map(|a| ctx.quests.get(a.tid).map(|t| wanted_monsters(t, a, |i| held(p, i)))).flatten().collect()
}

fn quest_packet(fields: Fields) -> anyhow::Result<archcore_net::Packet> {
    let s = &schema::QUEST;
    Ok(decode_packet(s, &build_packet(s, &fields))?)
}

/// PNJ de quête à portée qui donne (`give`) ou reprend la quête `tid` : son rang dans la liste des PNJ.
fn giver_near(ctx: &WorldCtx, st: &WorldState, sid: u32, tid: u32, give: bool) -> Option<usize> {
    let p = st.players.get(&sid)?;
    let at = p.ch.pos();
    ctx.npcs
        .npcs
        .iter()
        .enumerate()
        .filter_map(|(i, npc)| {
            let ev = npc.events.iter().find(|e| e.function == event_function::QUEST)?;
            let group = ev.param("QuestGroupID")?.trim().parse::<u32>().ok()?;
            let (offered, confirmed) = ctx.quests.group(group)?;
            (if give { offered } else { confirmed }).contains(&tid).then_some(())?;
            let d = crate::world::combat::dist2d(npc.pos, at);
            (d <= crate::world::npc_events::range::QUEST).then_some((d, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
}

/// Prise (`Accept`), remise (`Complete`) ou abandon (`Abandon`) d'une quête.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Accept,
    Complete,
    Abandon,
}

/// Passage chez le PNJ à portée (ou abandon depuis le journal) ; rien si aucun PNJ n'est à portée.
pub async fn act(world: &World, st: &mut WorldState, sid: u32, tid: u32, step: Step) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead) else { return Ok(()) };
    let (cid, name) = (p.ch.id, p.ch.name.clone());
    let qname = ctx.quests.get(tid).map(|t| t.name.clone()).unwrap_or_else(|| tid.to_string());
    let s = &schema::QUEST;
    if step == Step::Abandon {
        q::on_packet(ctx, st, sid, &quest_packet(Fields::new(s).with(0, q::op::CANCEL).with(1, cid).with(4, tid))?).await?;
        info!("[archbot] {name} abandonne la quête « {qname} » (elle n'avançait pas)");
        return Ok(());
    }
    let Some(i) = giver_near(ctx, st, sid, tid, step == Step::Accept) else {
        info!("[archbot] {name} : aucun PNJ à portée pour la quête « {qname} »");
        return Ok(());
    };
    let npc = &ctx.npcs.npcs[i];
    let ev = npc.events.iter().find(|e| e.function == event_function::QUEST).expect("événement de quête");
    let base = build_mini(&mini::EVENT_BASE, &Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(2, ev.event_id).with(3, event_function::QUEST));
    // Fenêtre des quêtes du PNJ, comme le client avant de prendre ou de rendre.
    let es = &schema::EVENT_QUEST;
    q::on_event(ctx, st, sid, &decode_packet(es, &build_packet(es, &Fields::new(es).with(0, 0).with(1, base.clone()).with(2, cid)))?);
    match step {
        Step::Accept => {
            if st.players.get(&sid).is_some_and(|p| p.quests.active(tid).is_some()) {
                return Ok(());
            }
            q::on_packet(ctx, st, sid, &quest_packet(Fields::new(s).with(0, q::op::ACCEPT).with(1, cid).with(2, base).with(4, tid))?).await?;
            let ok = st.players.get(&sid).is_some_and(|p| p.quests.active(tid).is_some());
            info!("[archbot] {name} {} la quête « {qname} » chez {}", if ok { "prend" } else { "ne peut pas prendre" }, npc.name);
        }
        Step::Complete => {
            let choice = if ctx.quests.get(tid).is_some_and(|t| !t.choices.is_empty()) { 0 } else { -1 };
            q::on_packet(ctx, st, sid, &quest_packet(Fields::new(s).with(0, q::op::COMPLETE).with(1, cid).with(2, base).with(4, tid).with(7, choice))?).await?;
            let ok = st.players.get(&sid).is_some_and(|p| p.quests.done.contains(&tid));
            info!("[archbot] {name} {} la quête « {qname} » chez {}", if ok { "rend" } else { "ne peut pas rendre" }, npc.name);
        }
        Step::Abandon => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::quests::{Gather, Hunt, QuestDrop};

    #[test]
    fn quetes_de_chasse_seulement() {
        let hunt = Some(Hunt { monster: 10, count: 5 });
        let base = QuestTemplate { tid: 1, hunts: [hunt, None], ..Default::default() };
        assert!(hunting_only(&base));
        // Objet laissé par le monstre : oui ; objet à trouver ailleurs, ramassage, objet remis au départ : non.
        let drop = QuestDrop { monster: 10, item: 500, rate: 50, count: 3 };
        assert!(hunting_only(&QuestTemplate { item: Some((500, 3)), drops: vec![drop], ..base.clone() }));
        assert!(!hunting_only(&QuestTemplate { item: Some((600, 1)), ..base.clone() }));
        assert!(!hunting_only(&QuestTemplate { gathers: [Some(Gather { object: 1, item: 2, count: 1 }), None, None, None, None], ..base.clone() }));
        assert!(!hunting_only(&QuestTemplate { trans_item: Some((7, 1)), ..base.clone() }));
        assert!(!hunting_only(&QuestTemplate { hunts: [None, None], ..base.clone() }));
        // Messager : rien à faire, ou rendre l'objet remis au départ ; pas un objet à trouver ailleurs ni une chasse.
        let talk = QuestTemplate { hunts: [None, None], ..base.clone() };
        assert!(messenger(&talk));
        assert!(messenger(&QuestTemplate { trans_item: Some((2995, 1)), item: Some((2995, 1)), ..talk.clone() }));
        assert!(!messenger(&QuestTemplate { item: Some((2995, 1)), ..talk.clone() }));
        assert!(!messenger(&QuestTemplate { trans_item: Some((7, 1)), item: Some((2995, 1)), ..talk.clone() }));
        assert!(!messenger(&base));
        // Monstres encore demandés : compte de A incomplet, B rempli ; objet laissé pas encore réuni.
        let two = QuestTemplate { hunts: [hunt, Some(Hunt { monster: 11, count: 2 })], drops: vec![QuestDrop { monster: 12, item: 500, rate: 100, count: 1 }], ..base };
        let a = q::ActiveQuest { tid: 1, count_a: 3, count_b: 2, journal: false };
        assert_eq!(wanted_monsters(&two, &a, |_| 0), vec![10, 12]);
        assert_eq!(wanted_monsters(&two, &a, |_| 1), vec![10]);
    }
}
