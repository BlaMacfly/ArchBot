//! Réparateurs (fonction 17 : forgerons…), état de l'équipement porté d'un bot, et passage chez le réparateur.
//!
//! ArchCore ne répare que des objets du sac (AgpmEventItemRepair, 0x34, op 0 : la grille de réparation du client) :
//! comme un joueur, le bot range chaque objet usé dans son sac, le fait réparer au prix du client plus la taxe de la
//! région (`repair::quote`), puis le porte de nouveau. Portée du PNJ, argent, objets inusables : les règles de
//! `repair.rs` et `equipment.rs` s'appliquent, le bot n'en contourne aucune.

use super::merchant::approach;
use crate::info;
use crate::world::npc_events::{in_range, range};
use crate::world::npcs::event_function;
use crate::world::{equipment, repair, tax, Player, World, WorldCtx, WorldState};
use archbot::world::Pos;
use archcore_net::packet::Value;
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, build_packet, decode_packet, Fields};

/// Réparateurs : où les aborder.
#[derive(Clone, Debug, Default)]
pub struct Repairers {
    pub list: Vec<Pos>,
}

impl Repairers {
    pub fn build(ctx: &WorldCtx) -> Self {
        let list = ctx.npcs.npcs.iter().filter(|n| n.events.iter().any(|e| e.function == event_function::ITEM_REPAIR)).filter_map(|n| approach(ctx, n)).collect();
        Repairers { list }
    }

    /// Le plus proche de `from`, à `max` unités au plus.
    pub fn nearest(&self, from: Pos, max: f64) -> Option<Pos> {
        self.list.iter().map(|p| (p.dist2d(from), *p)).filter(|(d, _)| *d <= max).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
    }
}

/// Objets portés qui s'usent et ne sont pas à pleine durabilité : (partie, IID, prix au PNJ, maximum, actuelle).
fn worn(ctx: &WorldCtx, p: &Player) -> Vec<(i64, u32, i64, i32, i32)> {
    let mut out: Vec<_> = p
        .inventory
        .equipment
        .iter()
        .filter_map(|(at, item)| {
            let d = ctx.catalog.get(item.tid)?;
            let e = d.equip.as_ref().filter(|e| e.wears())?;
            let current = e.current_durability(item.durability);
            (current < e.durability).then_some((*at, item.iid, d.npc_price, e.durability, current))
        })
        .collect();
    out.sort_by_key(|w| w.0);
    out
}

/// État de l'équipement porté : la plus basse part de durabilité restante (1 si rien n'est usé) et le prix de la
/// réparation de tout ce qui est usé, sans la taxe.
pub fn condition(ctx: &WorldCtx, p: &Player) -> (f64, u64) {
    let w = worn(ctx, p);
    let low = w.iter().map(|(_, _, _, max, cur)| *cur as f64 / (*max).max(1) as f64).fold(1.0, f64::min);
    let cost = w.iter().map(|(_, _, price, max, cur)| repair::repair_cost(*price, *max, *cur).max(0) as u64).sum();
    (low, cost)
}

/// Passage chez le réparateur à portée : chaque objet porté usé est rangé, réparé, puis porté de nouveau. Rien si
/// aucun réparateur n'est à portée.
pub async fn repair_worn(world: &World, st: &mut WorldState, sid: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead) else { return Ok(()) };
    let (name, cid) = (p.ch.name.clone(), p.ch.id);
    let Some(npc) = ctx.npcs.npcs.iter().filter(|n| n.events.iter().any(|e| e.function == event_function::ITEM_REPAIR)).find(|n| in_range(n, p, range::ITEM_REPAIR)) else {
        info!("[archbot] {name} : aucun réparateur à portée");
        return Ok(());
    };
    let event = build_mini(&mini::EVENT_BASE, &Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(3, event_function::ITEM_REPAIR));
    let s = &schema::EVENT_ITEM_REPAIR;
    let money_before = p.ch.money;
    let (mut repaired, mut failed) = (0, 0);
    for (at, iid, ..) in worn(ctx, p) {
        // Encore porté là (une rapière retirée emporte la dague de la main gauche, remise avec elle).
        let before: Vec<(i64, u32)> = st.players[&sid].inventory.equipment.iter().map(|(a, i)| (*a, i.iid)).collect();
        if !before.iter().any(|(a, i)| *a == at && *i == iid) || !equipment::unequip(ctx, st, sid, at, None, true).await? {
            failed += 1;
            continue;
        }
        let pl = &st.players[&sid];
        let taken: Vec<(i64, u32)> = before.into_iter().filter(|(_, i)| pl.inventory.items.contains_key(i)).collect();
        // Le devis du client : prix au PNJ, maximum, actuelle, taxe de la région.
        let items: Vec<(u32, Option<(i64, i32, i32, bool)>)> = taken
            .iter()
            .map(|(_, i)| {
                let found = pl.inventory.get(*i).and_then(|it| {
                    let d = ctx.catalog.get(it.tid)?;
                    let e = d.equip.as_ref()?;
                    Some((d.npc_price, e.durability, e.current_durability(it.durability), e.wears()))
                });
                (*i, found)
            })
            .filter(|(_, f)| f.is_some_and(|(_, max, cur, wears)| wears && cur < max))
            .collect();
        if let Ok(plan) = repair::quote(&items, tax::ratio_of(ctx, st, sid)) {
            let cost: i64 = plan.iter().map(|(_, _, c, _)| c).sum();
            let ids: Vec<i64> = plan.iter().map(|(i, ..)| *i as i64).collect();
            let grid = Value::List((0..20).map(|k| Value::Int(ids.get(k).copied().unwrap_or(0))).collect());
            let fields = Fields::new(s).with(0, repair::repair_op::REPAIR).with(1, event.clone()).with(2, cid).with(3, grid).with(4, cost).with(5, 0);
            let packet = decode_packet(s, &build_packet(s, &fields))?;
            repair::on_packet(ctx, st, sid, &packet).await?;
            let full = |i: &u32| {
                st.players[&sid].inventory.get(*i).is_some_and(|it| ctx.catalog.get(it.tid).and_then(|d| d.equip.as_ref()).is_some_and(|e| e.current_durability(it.durability) >= e.durability))
            };
            let done = plan.iter().filter(|(i, ..)| full(i)).count();
            repaired += done;
            failed += plan.len() - done;
        }
        // Porté de nouveau, main droite d'abord (la dague suit la rapière).
        let mut back = taken;
        back.sort_by_key(|(a, _)| if *a == equipment::part::HAND_RIGHT { 0 } else { 1 });
        for (_, i) in back {
            if !equipment::equip(ctx, st, sid, i, true).await? {
                info!("[archbot] {name} : objet {i} réparé mais pas porté de nouveau");
            }
        }
    }
    let paid = money_before.saturating_sub(st.players[&sid].ch.money);
    info!("[archbot] {name} chez {} : {repaired} objet(s) réparé(s) pour {paid}{}", npc.name, if failed > 0 { format!(", {failed} non réparé(s)") } else { String::new() });
    Ok(())
}
