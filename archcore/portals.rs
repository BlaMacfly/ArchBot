//! Portails : itinéraires (un à trois trajets) qu'un bot peut prendre vers un terrain de chasse lointain, et passage
//! au portail.
//!
//! Les trajets sont ceux du client (AgpmEventTeleport, `portal.rs`) : depuis l'objet portail d'un point, vers les
//! points de ses groupes visés qui ont une arrivée. Sont écartés les points des châteaux (`SpecialType` 2 à 4), de
//! retour seul (1) et, sauf en transit quand rien d'autre ne mène à un terrain, des zones de combat entre joueurs
//! (`RegionType` 1). Le passage rejoue les paquets du client :
//! demande au portail (op 4), puis trajet vers le point (op 0, nom en CP949) ; portée, race, combat, prix et taxe
//! restent ceux du serveur.

use super::grounds::Grounds;
use super::merchant::approach_at;
use super::perception::to_pos;
use crate::info;
use crate::world::combat::dist2d;
use crate::world::portal::{self, Point, MAX_USE_RANGE, REGION_PVP};
use crate::world::{World, WorldCtx, WorldState};
use archbot::world::{PortalHop, PortalRoute, Pos, MAX_PORTAL_HOPS};
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, build_packet, decode_packet, Fields};
use std::collections::HashMap;

/// Un portail ne sert que s'il est à cette distance à pied du bot au plus.
const WALK_TO_PORTAL: f64 = 20_000.0;
/// Terrain cherché à cette distance au plus de l'arrivée.
const LANDING_RADIUS: f64 = 20_000.0;
/// Une arrivée plus proche que cela du bot n'apporte rien.
const MIN_JUMP: f64 = 10_000.0;
/// Itinéraires proposés au plus.
const PROPOSED: usize = 3;
/// Trajets à la suite au plus, en recherche ordinaire.
const HOPS: usize = 3;
/// Recherche élargie (aucun terrain autrement) : marche jusqu'au portail au plus ; jusqu'à `MAX_PORTAL_HOPS` trajets, en passant au besoin par une zone de combat entre joueurs (l'arène de guilde est la seule
/// sortie du continent des DragonScion).
const WIDE_WALK: f64 = 60_000.0;
/// Entre deux trajets, le portail suivant est à cette distance à pied de l'arrivée au plus.
const HOP_WALK: f64 = 8_000.0;
/// Chaque trajet de plus compte comme cette marche (à longueur égale, le moins de portails).
const HOP_PENALTY: f64 = 2_000.0;

/// Un trajet possible : du portail `from` (où l'aborder) au point `to` (son numéro, son arrivée).
#[derive(Clone, Debug)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub to_id: u32,
    pub depart: Pos,
    pub landing: Pos,
    pub fee: u64,
    /// Le départ ou l'arrivée est une zone de combat entre joueurs, et l'arrivée en est une.
    pub pvp: bool,
    pub pvp_landing: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PortalNet {
    pub edges: Vec<Edge>,
    /// Pour chaque trajet, ceux qu'on peut prendre ensuite : portail à `HOP_WALK` de son arrivée, arrivée lointaine.
    pub next: Vec<Vec<usize>>,
}

fn usable(p: &Point) -> bool {
    p.special_type == 0
}

impl PortalNet {
    pub fn build(ctx: &WorldCtx) -> Self {
        let net = &ctx.portals;
        let mut edges = Vec::new();
        for portal in net.objects.values() {
            let Some(src) = net.points.get(&portal.point).filter(|p| usable(p)) else { continue };
            let Some(depart) = approach_at(ctx, portal.pos) else { continue };
            for dst in net.destinations(src) {
                let Some(at) = dst.at.filter(|_| usable(dst)) else { continue };
                let Some(to) = net.order.iter().find(|n| net.points.get(*n).is_some_and(|p| p.id == dst.id)) else { continue };
                let pvp_landing = dst.region_type == REGION_PVP;
                edges.push(Edge { pvp: pvp_landing || src.region_type == REGION_PVP, pvp_landing, from: portal.point.clone(), to: to.clone(), to_id: dst.id as u32, depart, landing: to_pos(at), fee: net.fee(&portal.point, to) as u64 });
            }
        }
        let next = edges
            .iter()
            .map(|e| (0..edges.len()).filter(|&j| edges[j].depart.dist2d(e.landing) <= HOP_WALK && edges[j].landing.dist2d(e.landing) > MIN_JUMP).collect())
            .collect();
        PortalNet { edges, next }
    }

    /// Enchaînements possibles (un trajet suivi d'un autre).
    pub fn links(&self) -> usize {
        self.next.iter().map(Vec::len).sum()
    }

    /// Itinéraires d'un bot (niveau, race, position) vers un terrain de chasse de son niveau : un premier portail à
    /// `WALK_TO_PORTAL` au plus, jusqu'à `MAX_PORTAL_HOPS` trajets (chaque portail suivant à `HOP_WALK` de l'arrivée
    /// précédente), une dernière arrivée lointaine, le terrain le plus proche de l'arrivée ; du moins long au plus
    /// long, un par terrain. `wide` : la recherche élargie, qui donne le terrain le plus proche à pied
    /// d'une arrivée, obstacles compris, et sa distance ; `money` : la bourse du bot (30 % de marge pour la taxe).
    #[allow(clippy::too_many_arguments)]
    pub fn routes(&self, ctx: &WorldCtx, grounds: &Grounds, level: i32, below: i32, above: i32, race: i64, from: Pos, money: u64, mut wide: Option<&mut dyn FnMut(Pos) -> Option<(f64, Pos)>>) -> Vec<PortalRoute> {
        let (max_walk, max_hops) = if wide.is_some() { (WIDE_WALK, MAX_PORTAL_HOPS) } else { (WALK_TO_PORTAL, HOPS) };
        let admits = |name: &str| ctx.portals.points.get(name).is_some_and(|p| p.admits(race));
        let far = wide.is_some();
        let ok = |e: &Edge| (far || !e.pvp) && admits(&e.from) && admits(&e.to);
        // Plus courts chemins (marche + pénalité par trajet), couche par couche : chaque trajet n'est gardé qu'à son
        // meilleur coût, avec les trajets qui y mènent.
        let mut best: HashMap<usize, (f64, Vec<usize>)> = HashMap::new();
        let mut layer: Vec<(usize, f64, Vec<usize>)> = Vec::new();
        for (i, e) in self.edges.iter().enumerate() {
            let walk = e.depart.dist2d(from);
            if walk <= max_walk && ok(e) {
                layer.push((i, walk, vec![i]));
            }
        }
        for depth in 1..=max_hops {
            let mut kept = Vec::new();
            for (i, cost, path) in layer {
                if best.get(&i).is_some_and(|(c, _)| *c <= cost) {
                    continue;
                }
                best.insert(i, (cost, path.clone()));
                kept.push((i, cost, path));
            }
            if depth == max_hops {
                break;
            }
            layer = Vec::new();
            for (i, cost, path) in &kept {
                for &j in &self.next[*i] {
                    let f = &self.edges[j];
                    if path.contains(&j) || !ok(f) {
                        continue;
                    }
                    let mut p = path.clone();
                    p.push(j);
                    layer.push((j, cost + self.edges[*i].landing.dist2d(f.depart) + HOP_PENALTY, p));
                }
            }
        }
        let mut near_landing: HashMap<u32, Option<(f64, Pos)>> = HashMap::new();
        let mut out: Vec<(f64, PortalRoute)> = Vec::new();
        for (i, (cost, path)) in &best {
            let e = &self.edges[*i];
            if e.pvp_landing || e.landing.dist2d(from) <= MIN_JUMP {
                continue;
            }
            let found = *near_landing.entry(e.to_id).or_insert_with(|| match &mut wide {
                Some(nearest) => nearest(e.landing),
                None => grounds.for_level(level, below, above, e.landing, LANDING_RADIUS).first().map(|g| (g.dist2d(e.landing), *g)),
            });
            let Some((on_foot, ground)) = found else { continue };
            let hops: Vec<PortalHop> = path.iter().map(|&k| &self.edges[k]).map(|h| PortalHop { id: h.to_id, depart: h.depart, landing: h.landing, fee: h.fee }).collect();
            if let Some(r) = PortalRoute::chain(&hops, ground).filter(|r| money >= r.fee + r.fee * 3 / 10) {
                out.push((cost + on_foot, PortalRoute { on_foot, ..r }));
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut seen: Vec<Pos> = Vec::new();
        out.retain(|(_, r)| {
            let new = !seen.iter().any(|g| g.dist2d(r.ground) < 3000.0);
            seen.push(r.ground);
            new
        });
        out.truncate(PROPOSED);
        out.into_iter().map(|(_, r)| r).collect()
    }
}

/// Passage au portail à portée qui mène au point numéro `to_id` : demande (op 4) puis trajet (op 0).
pub async fn use_portal(world: &World, st: &mut WorldState, sid: u32, to_id: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let net = &ctx.portals;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead) else { return Ok(()) };
    let (name, cid, at) = (p.ch.name.clone(), p.ch.id, p.ch.pos());
    let Some(to) = net.order.iter().find(|n| net.points.get(*n).is_some_and(|pt| pt.id == to_id as i64)).cloned() else { return Ok(()) };
    let dst = &net.points[&to];
    let near = net
        .objects
        .iter()
        .filter(|(_, o)| net.points.get(&o.point).is_some_and(|src| src.leads_to(dst)))
        .map(|(id, o)| (dist2d(o.pos, at), *id, o))
        .filter(|(d, ..)| *d <= MAX_USE_RANGE)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, object, portal)) = near else {
        info!("[archbot] {name} : aucun portail vers « {to} » à portée");
        return Ok(());
    };
    let from = portal.point.clone();
    let eb = &mini::EVENT_BASE;
    let base = build_mini(eb, &Fields::new(eb).with(0, crate::world::npcs::BASE_TYPE_OBJECT).with(1, object).with(3, 8));
    let s = &schema::EVENT_TELEPORT;
    let send = |fields: Fields| -> anyhow::Result<archcore_net::Packet> { Ok(decode_packet(s, &build_packet(s, &fields))?) };
    portal::on_packet(ctx, st, sid, &send(Fields::new(s).with(0, portal::op::REQUEST).with(1, base.clone()).with(2, cid))?).await?;
    let point = encoding_rs::EUC_KR.encode(&to).0.into_owned();
    portal::on_packet(ctx, st, sid, &send(Fields::new(s).with(0, portal::op::TELEPORT_POINT).with(1, base).with(2, cid).with(3, point))?).await?;
    let moved = st.players.get(&sid).is_some_and(|p| dist2d(p.ch.pos(), at) > MAX_USE_RANGE * 2.0);
    if moved {
        info!("[archbot] {name} prend le portail « {from} » → « {to} »");
    } else {
        info!("[archbot] {name} : trajet « {from} » → « {to} » refusé");
    }
    Ok(())
}
