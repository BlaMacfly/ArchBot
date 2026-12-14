//! Achat d'équipement : marchands qui vendent en or des pièces d'équipement, choix des pièces meilleures que celles
//! portées, et passage en boutique.
//!
//! Une pièce est meilleure si elle vaut plus que tout ce qu'elle ôterait (l'occupant de sa partie, et l'autre main pour
//! une arme à deux mains), d'après ses caractéristiques (`archbot::gear`), et le personnage doit pouvoir la porter
//! (niveau, race, classe, sexe). Le
//! passage rejoue les paquets du client (AgcmEventNPCTrade, 0x32 : ouverture, achat, fermeture) ; prix, taxe, portée du
//! PNJ et place dans le sac restent ceux de `npc_trade.rs`. Les pièces achetées sont portées par `EquipUpgrades`.

use super::merchant::{approach, gold_price, held, trade_packet, SHOP_RANGE};
use super::perception::to_pos;
use crate::info;
use crate::world::npc_trade::{self, trade_op};
use crate::world::npcs::event_function;
use crate::world::{equipment, Player, World, WorldCtx, WorldState};
use archbot::gear::ItemStats;
use archbot::world::{GearOffer, Pos};
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, Fields};
use std::collections::HashSet;

/// Part de la bourse que l'équipement peut prendre (le reste : potions, réparations).
const GEAR_SHARE: f64 = 0.5;
/// Marge sur les prix (taxe de la région).
const TAX_MARGIN: f64 = 1.3;
/// Pièces achetées au plus par passage.
const MAX_PIECES: usize = 2;

/// Un marchand qui vend en or des pièces d'équipement.
#[derive(Clone, Debug)]
pub struct GearShop {
    /// Où l'aborder.
    pub pos: Pos,
    /// Pièces de sa boutique (TID).
    pub items: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct GearShops {
    pub list: Vec<GearShop>,
}

/// Pièce d'équipement qu'un bot peut porter (ni monture ni arme montée).
fn piece(e: &crate::world::items::EquipData) -> bool {
    e.kind != equipment::KIND_MOUNT && e.part != equipment::part::RIDE && e.part != equipment::part::LANCER
}

/// Classe du personnage, pour peser les caractéristiques des pièces.
pub fn wearer(p: &Player) -> archbot::ClassKind {
    archbot::ClassKind::from_archlord(p.factors.ftype[2])
}

/// Caractéristiques de base d'une pièce vue par un porteur de classe `class`, pour `archbot::gear`.
pub fn stats(e: &crate::world::items::EquipData, class: archbot::ClassKind) -> ItemStats {
    let elem = e.spirit_damage.iter().fold((0, 0), |a, d| (a.0 + d.0, a.1 + d.1));
    ItemStats {
        level: e.level,
        weapon: e.kind == equipment::KIND_WEAPON,
        damage: (e.min_damage, e.max_damage.max(e.min_damage)),
        extra_damage: (elem.0 + e.heroic_min, elem.1 + e.heroic_max.max(e.heroic_min)),
        atk_speed: e.atk_speed,
        defense: e.defense,
        elem_defense: e.spirit_defense.iter().sum(),
        heroic_defense: e.heroic_def,
        hp: e.hp,
        ar: e.ar,
        pdr: e.pdr,
        block: e.block_rate,
        stat_bonus: e.stat_bonus,
        wearer: class,
    }
}

/// Caractéristiques de ce que porter `e` ôterait (vide : la partie est libre).
pub fn replaced(ctx: &WorldCtx, p: &Player, e: &crate::world::items::EquipData) -> Vec<ItemStats> {
    let at = equipment::target_part(&p.inventory, e);
    equipment::displaced(&p.inventory, &ctx.catalog, e, at)
        .iter()
        .filter_map(|part| p.inventory.equipment.get(part))
        .filter_map(|w| ctx.catalog.get(w.tid).and_then(|d| d.equip.as_ref()).map(|e| stats(e, wearer(p))))
        .collect()
}

/// `e` est permise au personnage et vaut mieux que ce qu'elle ôterait.
pub fn upgrade(ctx: &WorldCtx, p: &Player, e: &crate::world::items::EquipData) -> bool {
    let f = &p.factors;
    piece(e) && equipment::check(e, f.status[7] as i64, f.ftype[0] as i64, f.ftype[2] as i64, f.ftype[1] as i64).is_ok() && archbot::gear::better(&stats(e, wearer(p)), &replaced(ctx, p, e))
}

/// Gain de valeur de `e` sur ce qu'elle ôterait.
pub fn gain(ctx: &WorldCtx, p: &Player, e: &crate::world::items::EquipData) -> f64 {
    archbot::gear::gain(&stats(e, wearer(p)), &replaced(ctx, p, e))
}

/// Pièces à acheter parmi `items` avec `budget` : les plus grands gains de valeur d'abord (puis niveau d'objet le plus
/// haut, puis la moins chère), `MAX_PIECES` au plus ; ni une partie pour laquelle le sac a déjà mieux, ni
/// deux pièces qui se gênent (mêmes mains). Rend (TID, prix unitaire).
pub fn choose(ctx: &WorldCtx, p: &Player, items: &[u32], budget: f64) -> Vec<(u32, i64)> {
    // Parties déjà servies par une pièce du sac (portée au prochain `EquipUpgrades`).
    let mut taken: HashSet<i64> = p
        .inventory
        .items
        .values()
        .filter_map(|it| ctx.catalog.get(it.tid).and_then(|d| d.equip.as_ref()))
        .filter(|e| upgrade(ctx, p, e))
        .flat_map(|e| {
            let at = equipment::target_part(&p.inventory, e);
            let mut v = equipment::displaced(&p.inventory, &ctx.catalog, e, at);
            v.push(at);
            v
        })
        .collect();
    let mut cands: Vec<(f64, i64, u32, i64, &crate::world::items::EquipData)> = items
        .iter()
        .filter_map(|&tid| {
            let e = ctx.catalog.get(tid)?.equip.as_ref()?;
            let price = gold_price(ctx, tid)?;
            upgrade(ctx, p, e).then(|| (gain(ctx, p, e), e.level, tid, price, e))
        })
        .collect();
    // Plus grand progrès, puis niveau le plus haut, puis le moins cher.
    cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then(a.3.cmp(&b.3)));
    let mut left = budget;
    let mut out = Vec::new();
    for (_, _, tid, price, e) in cands {
        if out.len() >= MAX_PIECES {
            break;
        }
        let at = equipment::target_part(&p.inventory, e);
        let mut parts = equipment::displaced(&p.inventory, &ctx.catalog, e, at);
        parts.push(at);
        let cost = price as f64 * TAX_MARGIN;
        if parts.iter().any(|x| taken.contains(x)) || cost > left {
            continue;
        }
        left -= cost;
        taken.extend(parts);
        out.push((tid, price));
    }
    out
}

impl GearShops {
    /// PNJ marchands (fonction 9) qui vendent en or au moins une pièce d'équipement.
    pub fn build(ctx: &WorldCtx) -> Self {
        let mut list = Vec::new();
        for npc in &ctx.npcs.npcs {
            let Some(event) = npc.events.iter().find(|e| e.function == event_function::NPC_TRADE) else { continue };
            let mut items: Vec<u32> = npc_trade::shop_entries(&ctx.catalog, event)
                .iter()
                .map(|e| e.tid)
                .filter(|t| gold_price(ctx, *t).is_some() && ctx.catalog.get(*t).and_then(|d| d.equip.as_ref()).is_some_and(piece))
                .collect();
            items.sort_unstable();
            items.dedup();
            if items.is_empty() {
                continue;
            }
            let Some(pos) = approach(ctx, npc) else { continue };
            list.push(GearShop { pos, items });
        }
        GearShops { list }
    }

    /// Marchand le plus proche, à `max` unités au plus, qui vend une pièce meilleure que celle portée et payable avec
    /// la part de la bourse réservée à l'équipement ; avec le prix des pièces choisies, taxe comprise.
    pub fn for_player(&self, ctx: &WorldCtx, p: &Player, max: f64) -> Option<GearOffer> {
        let from = to_pos(p.ch.pos());
        let budget = p.ch.money as f64 * GEAR_SHARE;
        let mut near: Vec<(f64, &GearShop)> = self.list.iter().map(|s| (s.pos.dist2d(from), s)).filter(|(d, _)| *d <= max).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().find_map(|(_, s)| {
            let picks = choose(ctx, p, &s.items, budget);
            (!picks.is_empty()).then(|| GearOffer { at: s.pos, cost: picks.iter().map(|(_, price)| (*price as f64 * TAX_MARGIN).ceil() as u64).sum() })
        })
    }
}

/// Achat chez le marchand à portée qui vend de l'équipement : les pièces que `choose` retient dans sa boutique.
pub async fn buy(world: &World, st: &mut WorldState, sid: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead) else { return Ok(()) };
    let at = p.ch.pos();
    let name = p.ch.name.clone();
    let near = ctx
        .npcs
        .npcs
        .iter()
        .filter_map(|n| n.events.iter().find(|e| e.function == event_function::NPC_TRADE).map(|e| (n, e)))
        .filter(|(_, e)| npc_trade::shop_entries(&ctx.catalog, e).iter().any(|x| ctx.catalog.get(x.tid).and_then(|d| d.equip.as_ref()).is_some_and(piece)))
        .map(|(n, e)| (crate::world::combat::dist2d(n.pos, at), n, e))
        .filter(|(d, _, _)| *d <= SHOP_RANGE)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, npc, event)) = near else {
        info!("[archbot] {name} : aucun marchand d'équipement à portée");
        return Ok(());
    };
    let base = Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(2, event.event_id).with(3, event_function::NPC_TRADE);
    let s = &schema::EVENT_NPC_TRADE;
    npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(0, build_mini(&mini::EVENT_BASE, &base)).with(1, trade_op::ITEM))?).await?;
    let Some(shop) = st.players.get(&sid).and_then(|p| p.shop.as_ref()).map(|s| s.items.clone()) else {
        info!("[archbot] {name} : la boutique de {} ne s'ouvre pas", npc.name);
        return Ok(());
    };
    let tids: Vec<u32> = shop.iter().map(|it| it.tid).collect();
    let picks = {
        let p = &st.players[&sid];
        choose(ctx, p, &tids, p.ch.money as f64 * GEAR_SHARE)
    };
    let mut bought = Vec::new();
    for (tid, _) in picks {
        let Some(iid) = shop.iter().find(|it| it.tid == tid).map(|it| it.iid) else { continue };
        let before = held(st, sid, tid);
        let detail = build_mini(&mini::NPC_TRADE_DETAIL, &Fields::new(&mini::NPC_TRADE_DETAIL).with(2, 1));
        npc_trade::on_packet(ctx, st, sid, &trade_packet(Fields::new(s).with(1, trade_op::BUY).with(3, iid).with(4, detail))?).await?;
        if held(st, sid, tid) > before {
            bought.push(ctx.catalog.get(tid).map(|d| d.name.clone()).unwrap_or_default());
        }
    }
    npc_trade::close(st, sid);
    info!("[archbot] {name} chez {} : équipement acheté : {}", npc.name, if bought.is_empty() { "rien".to_string() } else { bought.join(", ") });
    Ok(())
}
