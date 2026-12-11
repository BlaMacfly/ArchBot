//! Portails : trajets qu'un bot peut prendre vers un terrain de chasse lointain, et passage au portail.
//!
//! Les trajets sont ceux du client (AgpmEventTeleport, `portal.rs`) : depuis l'objet portail d'un point, vers les
//! points de ses groupes visés qui ont une arrivée. Sont écartés les points des châteaux (`SpecialType` 2 à 4), de
//! retour seul (1) et des zones de combat entre joueurs (`RegionType` 1). Le passage rejoue les paquets du client :
//! demande au portail (op 4), puis trajet vers le point (op 0, nom en CP949) ; portée, race, combat, prix et taxe
//! restent ceux du serveur.

use super::grounds::Grounds;
use super::merchant::approach_at;
use super::perception::to_pos;
use crate::info;
use crate::world::combat::dist2d;
use crate::world::portal::{self, Point, MAX_USE_RANGE, REGION_PVP};
use crate::world::{World, WorldCtx, WorldState};
use archbot::world::{PortalRoute, Pos};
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

/// Un trajet possible : du portail `from` (où l'aborder) au point `to` (son numéro, son arrivée).
#[derive(Clone, Debug)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub to_id: u32,
    pub depart: Pos,
    pub landing: Pos,
    pub fee: u64,
}

#[derive(Clone, Debug, Default)]
pub struct PortalNet {
    pub edges: Vec<Edge>,
}

fn usable(p: &Point) -> bool {
    p.special_type == 0 && p.region_type != REGION_PVP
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
                edges.push(Edge { from: portal.point.clone(), to: to.clone(), to_id: dst.id as u32, depart, landing: to_pos(at), fee: net.fee(&portal.point, to) as u64 });
            }
        }
        PortalNet { edges }
    }

    /// Itinéraires d'un bot (niveau, race, position) vers un terrain de chasse de son niveau : un portail à
    /// `WALK_TO_PORTAL` au plus, une arrivée lointaine, le terrain le plus proche de l'arrivée ; du moins long au plus
    /// long, un par terrain.
    pub fn routes(&self, ctx: &WorldCtx, grounds: &Grounds, level: i32, below: i32, above: i32, race: i64, from: Pos) -> Vec<PortalRoute> {
        let admits = |name: &str| ctx.portals.points.get(name).is_some_and(|p| p.admits(race));
        let mut near_landing: HashMap<u32, Option<Pos>> = HashMap::new();
        let mut out: Vec<PortalRoute> = Vec::new();
        for e in self.edges.iter().filter(|e| e.depart.dist2d(from) <= WALK_TO_PORTAL && e.landing.dist2d(from) > MIN_JUMP && admits(&e.from) && admits(&e.to)) {
            let ground = *near_landing.entry(e.to_id).or_insert_with(|| grounds.for_level(level, below, above, e.landing, LANDING_RADIUS).first().copied());
            let Some(ground) = ground else { continue };
            out.push(PortalRoute { id: e.to_id, depart: e.depart, landing: e.landing, ground, fee: e.fee });
        }
        out.sort_by(|a, b| a.walk(from).total_cmp(&b.walk(from)));
        let mut seen: Vec<Pos> = Vec::new();
        out.retain(|r| {
            let new = !seen.iter().any(|g| g.dist2d(r.ground) < 3000.0);
            seen.push(r.ground);
            new
        });
        out.truncate(PROPOSED);
        out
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
    if !moved {
        info!("[archbot] {name} : trajet « {from} » → « {to} » refusé");
    }
    Ok(())
}
