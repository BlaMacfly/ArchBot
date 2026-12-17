//! Achat d'équipement : marchands qui vendent en or des pièces d'équipement, choix des pièces meilleures que celles
//! portées, et passage en boutique.
//!
//! Une pièce est meilleure si elle vaut plus que tout ce qu'elle ôterait (l'occupant de sa partie, et l'autre main pour
//! une arme à deux mains), d'après tout ce que l'exemplaire apporte (`archbot::gear` : modèle, renforcement, sertissages,
//! options), et le personnage doit pouvoir la porter
//! (niveau, race, classe, sexe). Le
//! passage rejoue les paquets du client (AgcmEventNPCTrade, 0x32 : ouverture, achat, fermeture) ; prix, taxe, portée du
//! PNJ et place dans le sac restent ceux de `npc_trade.rs`. Les pièces achetées sont portées par `EquipUpgrades`.

use super::merchant::{approach, gold_price, held, trade_packet, SHOP_RANGE};
use super::perception::to_pos;
use crate::info;
use crate::character::make_factors;
use crate::world::convert::{self, ItemConvert};
use crate::world::items::{EquipData, InventoryItem};
use crate::world::npc_trade::{self, trade_op};
use crate::world::npcs::event_function;
use crate::world::options::{fixed_options, Gear};
use crate::world::{equipment, heroic, Player, World, WorldCtx, WorldState};
use archbot::gear::{better, ordinary_hit, worth_buying, ItemStats, Procs};
use archbot::world::{GearOffer, Pos};
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, Fields};
use std::collections::HashSet;

/// Part de la bourse que l'équipement peut prendre (le reste : potions, réparations).
const GEAR_SHARE: f64 = 0.5;
/// La même part pour une pièce qui remplit un emplacement vide : une armure manquante passe avant un stock de potions.
const BARE_SHARE: f64 = 0.8;
/// Marge sur les prix (taxe de la région).
const TAX_MARGIN: f64 = 1.3;
/// Pièces achetées au plus par passage.
const MAX_PIECES: usize = 4;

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
fn piece(e: &EquipData) -> bool {
    e.kind != equipment::KIND_MOUNT && e.part != equipment::part::RIDE && e.part != equipment::part::LANCER
}

/// Classe du personnage, pour peser les caractéristiques des pièces.
pub fn wearer(p: &Player) -> archbot::ClassKind {
    archbot::ClassKind::from_archlord(p.factors.ftype[2])
}

/// Ce que la pièce `e` apporte à `p`, pour `archbot::gear` : modèle, renforcement et pierres (`convert::effective`),
/// options de l'exemplaire, de ses runes et options liées (celles de `equipment::worn_options`), appliqués par ArchCore
/// au personnage sans équipement. Les options à déclenchement comptent par leur effet
/// moyen (`archbot::gear::Procs`).
pub fn stats(ctx: &WorldCtx, p: &Player, e: &EquipData, conv: &ItemConvert, options: &[u16]) -> ItemStats {
    let Some(tpl) = ctx.templates.get(p.current_tid()).or_else(|| ctx.templates.get(p.ch.template_id)) else {
        return ItemStats { level: e.level, ..Default::default() };
    };
    let class = wearer(p);
    let eff = convert::effective(&ctx.convert, e, conv, |tid| ctx.catalog.get(tid).and_then(|d| d.stone));
    let mut tids = options.to_vec();
    tids.extend(conv.filled.iter().filter_map(|t| ctx.catalog.get(*t)).flat_map(|d| d.option_tids.iter().copied()));
    tids.extend(e.link_ids.iter().filter_map(|l| ctx.options.linked(*l, p.ch.level as i64)));
    let bare = make_factors(tpl, Some(&p.ch));
    let mut f = equipment::with_equipment(bare.clone(), std::slice::from_ref(&eff));
    ctx.options.apply(&mut f, &tids);
    let fx = ctx.options.gear(&tids);
    let mods = &fx.mods;
    let extra = |v: &[i32; 15], b: &[i32; 15]| (1..=8).chain([heroic::ATTR]).map(|i| v[i] - b[i]).sum::<i32>();
    let stat_bonus = [0usize, 1, 2, 3, 6].map(|i| (f.status[i] - bare.status[i]) / 100);
    let weapon = e.kind == equipment::KIND_WEAPON;
    let damage = (f.damage_min[0] - bare.damage_min[0], f.damage_max[0] - bare.damage_max[0]);
    let extra_damage = (extra(&f.damage_min, &bare.damage_min), extra(&f.damage_max, &bare.damage_max));
    // Coup moyen : celui de l'arme, ou d'une arme ordinaire de son niveau pour une autre pièce.
    let ordinary = ordinary_hit(p.ch.level as i64);
    let hit = if weapon { f64::from(damage.0 + damage.1 + extra_damage.0 + extra_damage.1.max(extra_damage.0)) / 2.0 } else { ordinary };
    let haste = if weapon { 0.0 } else { f64::from(f.attack[2] - bare.attack[2]) / 60.0 * ordinary };
    let procs = procs(&fx, f64::from(if weapon { f.attack[2] } else { bare.attack[2] }) / 60.0, hit);
    ItemStats {
        level: e.level,
        weapon,
        damage,
        extra_damage,
        atk_speed: if weapon { f.attack[2] } else { 0 },
        defense: f.defense_point[0] - bare.defense_point[0],
        elem_defense: (1..=8).map(|i| f.defense_point[i] - bare.defense_point[i]).sum(),
        heroic_defense: f.defense_point[heroic::ATTR] - bare.defense_point[heroic::ATTR],
        hp: f.point_max[0] - bare.point_max[0],
        mp: f.point_max[1] - bare.point_max[1],
        ar: f.point_max[8] - bare.point_max[8],
        pdr: f.point_max[9] - bare.point_max[9] + mods.evade.max(mods.dodge).round() as i32,
        block: f.defense_rate[9] - bare.defense_rate[9],
        resist: f.defense_rate[0] - bare.defense_rate[0],
        skill_block: f.defense_rate[10] - bare.defense_rate[10],
        haste,
        procs,
        stat_bonus,
        wearer: class,
    }
}

/// Options à déclenchement d'une pièce, pour `archbot::gear`. Une blessure ou un étourdissement en remplace un autre
/// (`effects::push`) : le plus fort seul compte. « Critical » sans chance (dégâts critiques en plus) ne vaut que sur une
/// pièce qui donne aussi la chance.
fn procs(fx: &Gear, hits: f64, hit: f64) -> Procs {
    let secs = |ms: u64| ms as f64 / 1000.0;
    let strongest = |v: Vec<(f64, f64, f64)>| v.into_iter().max_by(|a, b| (a.0 * a.1 * a.2).total_cmp(&(b.0 * b.1 * b.2))).unwrap_or_default();
    let wound = strongest(fx.wounds.iter().map(|w| (w.rate, secs(w.duration_ms), w.damages.iter().map(|(_, d)| f64::from(*d)).sum())).collect());
    let stun = strongest(fx.stuns.iter().map(|(rate, ms)| (*rate, secs(*ms), 1.0)).collect());
    Procs {
        hits,
        hit,
        crit: (fx.mods.crit_rate, fx.mods.crit_dmg),
        wound,
        stun: (stun.0, stun.1),
        drain: (fx.mods.to_hp_rate, fx.mods.to_hp),
        regen: (fx.regen_hp, fx.regen_mp),
    }
}

/// Ce que l'exemplaire `it`, du modèle `e`, apporte à `p`.
pub fn item_stats(ctx: &WorldCtx, p: &Player, it: &InventoryItem, e: &EquipData) -> ItemStats {
    stats(ctx, p, e, &it.conv, &it.options)
}

/// Pièce neuve d'une boutique : options fixes de son modèle seulement.
fn new_stats(ctx: &WorldCtx, p: &Player, tid: u32, e: &EquipData) -> ItemStats {
    stats(ctx, p, e, &ItemConvert::default(), fixed_options(&ctx.catalog, tid).unwrap_or(&[]))
}

/// Ce qu'apportent les pièces que porter `e` ôterait (vide : la partie est libre).
pub fn replaced(ctx: &WorldCtx, p: &Player, e: &EquipData) -> Vec<ItemStats> {
    let at = equipment::target_part(&p.inventory, e);
    equipment::displaced(&p.inventory, &ctx.catalog, e, at)
        .iter()
        .filter_map(|part| p.inventory.equipment.get(part))
        .filter_map(|w| ctx.catalog.get(w.tid).and_then(|d| d.equip.as_ref()).map(|e| item_stats(ctx, p, w, e)))
        .collect()
}

/// Gain de valeur de la pièce `e` (caractéristiques `new`) si le personnage peut la porter et qu'elle convient face à ce
/// qu'elle ôterait (`wanted` : `better` pour une pièce du sac, `worth_buying` pour un achat).
fn upgrade(ctx: &WorldCtx, p: &Player, e: &EquipData, new: impl FnOnce() -> ItemStats, wanted: fn(&ItemStats, &[ItemStats]) -> bool) -> Option<f64> {
    let f = &p.factors;
    if !piece(e) || equipment::check(e, f.status[7] as i64, f.ftype[0] as i64, f.ftype[2] as i64, f.ftype[1] as i64).is_err() {
        return None;
    }
    let (new, old) = (new(), replaced(ctx, p, e));
    wanted(&new, &old).then(|| archbot::gear::gain(&new, &old))
}

/// Pièces à acheter parmi `items` avec la bourse du personnage (`GEAR_SHARE`, `BARE_SHARE` pour un emplacement vide) : les plus grands gains de valeur d'abord (puis niveau d'objet le plus
/// haut, puis la moins chère), `MAX_PIECES` au plus ; ni une partie pour laquelle le sac a déjà mieux, ni
/// deux pièces qui se gênent (mêmes mains). Rend (TID, prix unitaire).
pub fn choose(ctx: &WorldCtx, p: &Player, items: &[u32]) -> Vec<(u32, i64)> {
    // Parties déjà servies par une pièce du sac (portée au prochain `EquipUpgrades`).
    let mut taken: HashSet<i64> = p
        .inventory
        .items
        .values()
        .filter_map(|it| ctx.catalog.get(it.tid).and_then(|d| d.equip.as_ref()).map(|e| (it, e)))
        .filter(|(it, e)| upgrade(ctx, p, e, || item_stats(ctx, p, it, e), better).is_some())
        .flat_map(|(_, e)| {
            let at = equipment::target_part(&p.inventory, e);
            let mut v = equipment::displaced(&p.inventory, &ctx.catalog, e, at);
            v.push(at);
            v
        })
        .collect();
    let mut cands: Vec<(f64, i64, u32, i64, &EquipData)> = items
        .iter()
        .filter_map(|&tid| {
            let e = ctx.catalog.get(tid)?.equip.as_ref()?;
            let price = gold_price(ctx, tid)?;
            upgrade(ctx, p, e, || new_stats(ctx, p, tid, e), worth_buying).map(|gain| (gain, e.level, tid, price, e))
        })
        .collect();
    // Plus grand progrès, puis niveau le plus haut, puis le moins cher.
    cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then(a.3.cmp(&b.3)));
    let purse = p.ch.money as f64;
    let mut spent = 0.0;
    let mut out = Vec::new();
    for (_, _, tid, price, e) in cands {
        if out.len() >= MAX_PIECES {
            break;
        }
        let at = equipment::target_part(&p.inventory, e);
        let mut parts = equipment::displaced(&p.inventory, &ctx.catalog, e, at);
        parts.push(at);
        let cost = price as f64 * TAX_MARGIN;
        if parts.iter().any(|x| taken.contains(x)) || spent + cost > purse * share(p.inventory.equipment.keys().any(|x| parts.contains(x))) {
            continue;
        }
        spent += cost;
        taken.extend(parts);
        out.push((tid, price));
    }
    out
}

/// Part de la bourse permise pour une pièce, selon qu'elle en remplace une (`worn`) ou remplit un emplacement vide.
fn share(worn: bool) -> f64 {
    if worn { GEAR_SHARE } else { BARE_SHARE }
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
        let mut near: Vec<(f64, &GearShop)> = self.list.iter().map(|s| (s.pos.dist2d(from), s)).filter(|(d, _)| *d <= max).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().find_map(|(_, s)| {
            let picks = choose(ctx, p, &s.items);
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
        choose(ctx, p, &tids)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_emplacement_vide_passe_avant_les_potions() {
        // Bourse de 35 : une pièce à 21 (27,3 avec la marge de taxe) n'est achetée que si rien n'est porté à sa place.
        let cost = 21.0 * TAX_MARGIN;
        assert!(cost <= 35.0 * share(false) && cost > 35.0 * share(true));
    }
}
