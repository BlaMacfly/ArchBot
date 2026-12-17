//! Marchands : ceux qui vendent des potions (et des munitions), le butin sans usage d'un bot, et le passage en
//! boutique.
//!
//! Le passage rejoue les paquets du client (AgcmEventNPCTrade, 0x32) : ouverture de la boutique (op 0), vente de
//! chaque objet sans usage (op 3), achat des potions et des munitions de l'arme tenue (op 2), puis fermeture. Prix, taxe de la région, portée du PNJ,
//! place dans le sac, objets verrouillés ou de quête : les règles de `npc_trade.rs` s'appliquent, le bot n'en contourne
//! aucune. Les ventes s'étalent sur plusieurs tours d'IA : chacune est une écriture en base, et un sac plein vendu d'un
//! coup ferait attendre tout le monde.

use super::perception::to_pos;
use crate::world::npc_trade::{self, trade_op};
use crate::world::npcs::{event_function, Npc};
use crate::world::{equipment, item_lock, trade, World, WorldCtx, WorldState};
use crate::info;
use archbot::world::{MerchantView, Pos};
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, build_packet, decode_packet, Fields};
use std::time::Instant;

/// Distance au plus du PNJ pour commercer (`range::NPC_TRADE`, 600, plus la marge du serveur).
pub const SHOP_RANGE: f64 = 650.0;
/// Part de l'argent du bot qu'un achat de potions peut dépenser.
const SPEND_SHARE: f64 = 0.6;
/// Objets vendus au plus par tour d'IA.
const SALES_PER_TICK: usize = 5;
/// Un archer qui n'a plus de munitions cherche un marchand qui en vend jusqu'à ce multiple de `MaxTravelUnits` : sans
/// elles, il ne peut plus chasser.
const EMPTY_QUIVER_REACH: f64 = 3.0;

/// Un marchand qui vend des potions de vie.
#[derive(Clone, Debug)]
pub struct Merchant {
    /// Où l'aborder : sa position, ou un point praticable à côté.
    pub pos: Pos,
    /// Potions de vie de sa boutique (TID).
    pub hp_potions: Vec<u32>,
    /// Munitions de sa boutique (flèches, carreaux : TID).
    pub ammo: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Merchants {
    pub list: Vec<Merchant>,
}

/// Niveau, race, classe et sexe d'un personnage (facteurs d'ArchCore), pour les restrictions d'usage.
type Who = (i64, i64, i64, i64);

fn who(p: &crate::world::Player) -> Who {
    let f = &p.factors;
    (f.status[7] as i64, f.ftype[0] as i64, f.ftype[2] as i64, f.ftype[1] as i64)
}

/// Le personnage peut boire la potion `tid` (restrictions de niveau, race, classe, sexe).
fn usable(ctx: &WorldCtx, tid: u32, w: Who) -> bool {
    ctx.catalog.get(tid).is_some_and(|d| d.use_restrict.as_ref().is_none_or(|r| r.check(w.0, w.1, w.2, w.3).is_ok()))
}

impl Merchants {
    /// PNJ dont la boutique (fonction 9) vend au moins une potion de vie.
    pub fn build(ctx: &WorldCtx) -> Self {
        let mut list = Vec::new();
        for npc in &ctx.npcs.npcs {
            let Some(event) = npc.events.iter().find(|e| e.function == event_function::NPC_TRADE) else { continue };
            let mut hp = Vec::new();
            let mut ammo = Vec::new();
            for entry in npc_trade::shop_entries(&ctx.catalog, event) {
                let Some(d) = ctx.catalog.get(entry.tid) else { continue };
                if matches!(entry.tid, crate::world::ammo::ARROW | crate::world::ammo::BOLT) && d.charisma_price == 0 && d.coin_price == 0 {
                    ammo.push(entry.tid);
                    continue;
                }
                let Some(potion) = d.potion.as_ref() else { continue };
                if d.npc_price <= 0 || d.charisma_price > 0 || d.coin_price > 0 {
                    continue;
                }
                if potion.hp > 0 {
                    hp.push(entry.tid);
                }
            }
            if hp.is_empty() {
                continue;
            }
            let Some(pos) = approach(ctx, npc) else { continue };
            list.push(Merchant { pos, hp_potions: hp, ammo });
        }
        Merchants { list }
    }

    /// Marchand le plus proche de `from`, à `max` unités au plus, qui vend une potion de vie que le personnage peut
    /// boire ; avec le prix de la moins chère de ces potions. Pour un personnage dont l'arme use des munitions, le
    /// plus proche qui en vend aussi, s'il y en a un à portée (jusqu'à `EMPTY_QUIVER_REACH` fois plus loin s'il n'en a
    /// plus) ; avec leur prix à l'unité.
    pub fn for_player(&self, ctx: &WorldCtx, p: &crate::world::Player, max: f64) -> Option<MerchantView> {
        let from = to_pos(p.ch.pos());
        let w = who(p);
        let needed = crate::world::ammo::needed(ctx, p).map(|(tid, _)| tid);
        let empty = needed.is_some_and(|t| crate::world::ammo::count(&p.inventory, t) <= 0);
        let views: Vec<(f64, MerchantView)> = self
            .list
            .iter()
            .filter_map(|m| {
                let price = m.hp_potions.iter().filter(|t| usable(ctx, **t, w)).filter_map(|t| ctx.catalog.get(*t)).map(|d| d.npc_price).min()?;
                let ammo_price = needed.filter(|t| m.ammo.contains(t)).and_then(|t| ctx.catalog.get(t)).map(|d| d.npc_price.max(0) as u64);
                let d = m.pos.dist2d(from);
                let reach = if empty && ammo_price.is_some() { max * EMPTY_QUIVER_REACH } else { max };
                (d <= reach).then_some((d, MerchantView { pos: m.pos, potion_price: price.max(1) as u64, ammo_price }))
            })
            .collect();
        let nearest = |v: &mut dyn Iterator<Item = &(f64, MerchantView)>| v.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, m)| *m);
        nearest(&mut views.iter().filter(|(_, m)| m.ammo_price.is_some())).or_else(|| nearest(&mut views.iter()))
    }
}

/// Point où aborder un PNJ : sa position si le sol y est praticable, sinon le plus proche point praticable à 150, 300
/// ou 450 unités autour (le PNJ reste à portée de commerce).
pub fn approach(ctx: &WorldCtx, npc: &Npc) -> Option<Pos> {
    approach_at(ctx, npc.pos)
}

/// Point où aborder ce qui se trouve en `at` (PNJ, portail) : là si le sol est praticable, sinon le plus proche point
/// praticable à 150, 300 ou 450 unités autour.
pub fn approach_at(ctx: &WorldCtx, at: archcore_net::Vec3) -> Option<Pos> {
    let (x, z) = (at.x as f64, at.z as f64);
    if !ctx.map.is_blocked(x, z) {
        return Some(to_pos(at));
    }
    for r in [150.0, 300.0, 450.0] {
        for k in 0..8 {
            let a = k as f64 * std::f64::consts::FRAC_PI_4;
            let (px, pz) = (x + r * a.cos(), z + r * a.sin());
            if !ctx.map.is_blocked(px, pz) {
                return Some(Pos::new(px as f32, ctx.map.height(px, pz).unwrap_or(at.y), pz as f32));
            }
        }
    }
    None
}

/// Objets du sac sans usage pour le bot, qu'un marchand reprend : butin (matériaux…), équipement qu'il ne peut pas
/// porter ou moins bon que le sien. Restent : potions, parchemins, pierres, consommables, objets de quête, d'événement,
/// de la boutique payante, montures, objets verrouillés ou proposés à l'échange, objets sans prix de reprise.
pub fn junk(ctx: &WorldCtx, st: &WorldState, sid: u32) -> Vec<u32> {
    let Some(p) = st.players.get(&sid) else { return Vec::new() };
    let w = who(p);
    p.inventory
        .items
        .values()
        .filter(|it| {
            let Some(d) = ctx.catalog.get(it.tid) else { return false };
            if d.pc_price <= 0 || d.potion.is_some() || d.scroll.is_some() || d.stone.is_some() || d.usable_type != 0 || d.use_restrict.is_some() {
                return false;
            }
            if d.cash != 0 || d.event_item || ctx.catalog.quest_items.contains_key(&it.tid) {
                return false;
            }
            // Objet qu'une quête en cours demande (acheté pour elle, par exemple), matériau de sa recette, outil de
            // production : gardé.
            if p.quests.active.iter().filter_map(|a| ctx.quests.get(a.tid)).any(|t| {
                t.item.is_some_and(|(item, _)| item == it.tid || ctx.product.composes.get(&item).is_some_and(|c| c.materials.iter().any(|(m, _)| *m == it.tid)))
            }) {
                return false;
            }
            if ctx.product.tools.values().any(|t| *t == it.tid) {
                return false;
            }
            if item_lock::is_locked(st, sid, it.iid) || trade::is_offered(st, sid, it.iid) {
                return false;
            }
            match d.equip.as_ref() {
                None => true,
                Some(e) => {
                    if e.kind == equipment::KIND_MOUNT || e.part == equipment::part::RIDE || e.part == equipment::part::LANCER {
                        return false;
                    }
                    // Portable et meilleur que ce qu'il porte : gardé pour `EquipUpgrades`.
                    let wearable = equipment::check(e, w.0, w.1, w.2, w.3).is_ok();
                    !(wearable && archbot::gear::better(&super::gear::item_stats(ctx, p, it, e), &super::gear::replaced(ctx, p, e)))
                }
            }
        })
        .map(|it| it.iid)
        .collect()
}

/// Le marchand vend l'objet `tid` en or seul (ni charisme ni pièces de sanctuaire) : son prix unitaire.
pub fn gold_price(ctx: &WorldCtx, tid: u32) -> Option<i64> {
    ctx.catalog.get(tid).filter(|d| d.npc_price > 0 && d.charisma_price == 0 && d.coin_price == 0).map(|d| d.npc_price)
}

/// PNJ marchands (fonction 9) qui vendent en or seul un des objets `wanted` : (objet, où aborder le PNJ).
pub fn vendors(ctx: &WorldCtx, wanted: &std::collections::HashSet<u32>) -> Vec<(u32, Pos)> {
    let mut out = Vec::new();
    for npc in &ctx.npcs.npcs {
        let Some(event) = npc.events.iter().find(|e| e.function == event_function::NPC_TRADE) else { continue };
        let sold: Vec<u32> = npc_trade::shop_entries(&ctx.catalog, event).iter().map(|e| e.tid).filter(|t| wanted.contains(t) && gold_price(ctx, *t).is_some()).collect();
        if sold.is_empty() {
            continue;
        }
        let Some(pos) = approach(ctx, npc) else { continue };
        out.extend(sold.into_iter().map(|t| (t, pos)));
    }
    out
}

/// Achat de `count` exemplaires de l'objet `tid` chez le marchand le plus proche à portée qui le vend, par les
/// paquets du client (ouverture, achat par piles, fermeture). Rend le nombre d'exemplaires reçus.
pub async fn buy_item(world: &World, st: &mut WorldState, sid: u32, tid: u32, count: i64) -> anyhow::Result<i64> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead) else { return Ok(0) };
    let at = p.ch.pos();
    let near = ctx
        .npcs
        .npcs
        .iter()
        .filter_map(|n| n.events.iter().find(|e| e.function == event_function::NPC_TRADE).map(|e| (n, e)))
        .filter(|(_, e)| npc_trade::shop_entries(&ctx.catalog, e).iter().any(|x| x.tid == tid))
        .map(|(n, e)| (crate::world::combat::dist2d(n.pos, at), n, e))
        .filter(|(d, _, _)| *d <= SHOP_RANGE)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, npc, event)) = near else { return Ok(0) };
    let base = Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(2, event.event_id).with(3, event_function::NPC_TRADE);
    let s = &schema::EVENT_NPC_TRADE;
    npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(0, build_mini(&mini::EVENT_BASE, &base)).with(1, trade_op::ITEM))?).await?;
    let Some(iid) = st.players.get(&sid).and_then(|p| p.shop.as_ref()).and_then(|s| s.items.iter().find(|it| it.tid == tid).map(|it| it.iid)) else {
        npc_trade::close(st, sid);
        return Ok(0);
    };
    let stack = ctx.catalog.get(tid).map(|d| d.stack.max(1)).unwrap_or(1);
    let before = held(st, sid, tid);
    let mut left = count;
    while left > 0 {
        let n = left.min(stack);
        let was = held(st, sid, tid);
        let detail = build_mini(&mini::NPC_TRADE_DETAIL, &Fields::new(&mini::NPC_TRADE_DETAIL).with(2, n));
        npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(1, trade_op::BUY).with(3, iid).with(4, detail))?).await?;
        let got = held(st, sid, tid) - was;
        if got <= 0 {
            break;
        }
        left -= got;
    }
    npc_trade::close(st, sid);
    let got = held(st, sid, tid) - before;
    info!("[archbot] {} achète {got} × {} chez {} pour une quête", st.players[&sid].ch.name, ctx.catalog.get(tid).map(|d| d.name.as_str()).unwrap_or("?"), npc.name);
    Ok(got)
}

/// Exemplaires de l'objet `tid` dans le sac.
pub fn held(st: &WorldState, sid: u32, tid: u32) -> i64 {
    st.players.get(&sid).map(|p| p.inventory.items.values().filter(|i| i.tid == tid).map(|i| i.count).sum()).unwrap_or(0)
}

pub fn trade_packet(fields: Fields) -> anyhow::Result<archcore_net::Packet> {
    let s = &schema::EVENT_NPC_TRADE;
    Ok(decode_packet(s, &build_packet(s, &fields))?)
}

/// Passage en cours chez un marchand : ce qu'il veut acheter (potions de vie, de mana, munitions) et ce qu'il a déjà vendu.
#[derive(Clone, Copy, Debug, Default)]
pub struct Visit {
    pub hp: u32,
    pub mp: u32,
    pub ammo: u32,
    pub sold: usize,
    pub earned: u64,
}

/// Passage chez le marchand à portée : vend le butin sans usage, puis achète `hp` potions de vie et `mp` de mana au
/// plus (la meilleure que le bot peut boire et payer, 60 % de son argent au plus), et `ammo` munitions de l'arme tenue
/// (60 % de ce qui reste au plus). Rien si aucun marchand n'est à portée. Rend faux tant qu'il reste à vendre : à rappeler
/// au tour suivant.
pub async fn shop(world: &World, st: &mut WorldState, sid: u32, visit: &mut Visit) -> anyhow::Result<bool> {
    let Visit { hp, mp, ammo, .. } = *visit;
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid) else { return Ok(true) };
    if p.dead || !p.in_game {
        return Ok(true);
    }
    let at = p.ch.pos();
    let name = p.ch.name.clone();
    let near = ctx
        .npcs
        .npcs
        .iter()
        .filter(|n| n.events.iter().any(|e| e.function == event_function::NPC_TRADE))
        .map(|n| (crate::world::combat::dist2d(n.pos, at), n))
        .filter(|(d, _)| *d <= SHOP_RANGE)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| n);
    let Some(npc) = near else {
        info!("[archbot] {name} : aucun marchand à portée");
        return Ok(true);
    };
    let event = npc.events.iter().find(|e| e.function == event_function::NPC_TRADE).expect("fonction de boutique");
    let base = Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(2, event.event_id).with(3, event_function::NPC_TRADE);
    let s = &schema::EVENT_NPC_TRADE;
    npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(0, build_mini(&mini::EVENT_BASE, &base)).with(1, trade_op::ITEM))?).await?;
    if st.players.get(&sid).is_none_or(|p| p.shop.is_none()) {
        info!("[archbot] {name} : la boutique de {} ne s'ouvre pas", npc.name);
        return Ok(true);
    }
    // Vente : une partie du sac par tour ; attaqué, il garde le reste pour une autre fois.
    let money_before = st.players[&sid].ch.money;
    let hurried = Instant::now() < st.players[&sid].timers.combat_until;
    let to_sell = if hurried { Vec::new() } else { junk(ctx, st, sid) };
    for &iid in to_sell.iter().take(SALES_PER_TICK) {
        npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(1, trade_op::SELL).with(3, iid))?).await?;
    }
    let kept = to_sell.iter().filter(|iid| st.players[&sid].inventory.get(**iid).is_some()).count();
    visit.sold += to_sell.len() - kept;
    visit.earned += st.players[&sid].ch.money.saturating_sub(money_before);
    // Encore à vendre (et la vente avance) : la suite au prochain tour.
    if to_sell.len() > SALES_PER_TICK && kept < to_sell.len() {
        npc_trade::close(st, sid);
        return Ok(false);
    }
    let (sold, earned) = (visit.sold, visit.earned);
    // Achat : pour chaque sorte, la potion qui rend le plus que le bot peut boire.
    let mut bought = Vec::new();
    for (want, mana) in [(hp, false), (mp, true)] {
        if want == 0 {
            continue;
        }
        let p = &st.players[&sid];
        let w = who(p);
        let max_hp = if mana { p.factors.point_max[1] } else { p.factors.point_max[0] } as i64;
        let items = p.shop.as_ref().map(|s| s.items.clone()).unwrap_or_default();
        let best = items
            .iter()
            .filter_map(|it| ctx.catalog.get(it.tid).map(|d| (it, d)))
            .filter(|(it, d)| usable(ctx, it.tid, w) && d.npc_price > 0 && d.charisma_price == 0 && d.coin_price == 0)
            .filter_map(|(it, d)| {
                let po = d.potion.as_ref()?;
                let v = if mana { po.mp } else { po.hp } as i64;
                (v > 0).then(|| (it.iid, it.tid, d.npc_price, d.stack, if po.percent { v * max_hp / 100 } else { v }))
            })
            .filter(|(_, _, price, _, _)| (*price as f64) <= p.ch.money as f64 * SPEND_SHARE)
            .max_by_key(|(_, _, _, _, heal)| *heal);
        let Some((iid, tid, price, stack, _)) = best else { continue };
        let budget = (p.ch.money as f64 * SPEND_SHARE) as i64;
        let count = (want as i64).min(budget / price.max(1)).min(stack.max(1));
        if count < 1 {
            continue;
        }
        let detail = build_mini(&mini::NPC_TRADE_DETAIL, &Fields::new(&mini::NPC_TRADE_DETAIL).with(2, count));
        let before = held(st, sid, tid);
        npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(1, trade_op::BUY).with(3, iid).with(4, detail))?).await?;
        let got = held(st, sid, tid) - before;
        if got > 0 {
            bought.push(format!("{got} × {}", ctx.catalog.get(tid).map(|d| d.name.as_str()).unwrap_or("?")));
        }
    }
    // Munitions de l'arme tenue (flèches, carreaux) : une pile au plus.
    let needed = st.players.get(&sid).and_then(|p| crate::world::ammo::needed(ctx, p)).map(|(tid, _)| tid);
    if let (Some(tid), true) = (needed, ammo > 0) {
        let p = &st.players[&sid];
        let entry = p.shop.as_ref().and_then(|s| s.items.iter().find(|it| it.tid == tid).map(|it| it.iid));
        if let (Some(iid), Some(d)) = (entry, ctx.catalog.get(tid)) {
            let budget = (p.ch.money as f64 * SPEND_SHARE) as i64;
            let count = (ammo as i64).min(d.stack.max(1)).min(if d.npc_price > 0 { budget / d.npc_price } else { i64::MAX });
            if count >= 1 {
                let detail = build_mini(&mini::NPC_TRADE_DETAIL, &Fields::new(&mini::NPC_TRADE_DETAIL).with(2, count));
                let before = held(st, sid, tid);
                npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(1, trade_op::BUY).with(3, iid).with(4, detail))?).await?;
                let got = held(st, sid, tid) - before;
                if got > 0 {
                    bought.push(format!("{got} × {}", d.name));
                }
            }
        }
    }
    npc_trade::close(st, sid);
    info!(
        "[archbot] {name} chez {} : {} objet(s) vendu(s) pour {earned}, achat : {}",
        npc.name,
        sold,
        if bought.is_empty() { "rien".to_string() } else { bought.join(", ") }
    );
    Ok(true)
}
