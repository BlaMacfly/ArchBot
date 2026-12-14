//! Parchemins de voyage des bots : « Passport » (retour au village) et « Roundtrip Passport » (aller-retour), que les
//! monstres laissent tomber et que le bot garde (jamais vendus avec le butin).
//!
//! Le bot les lit par le message du client (AGPMITEM op 3, comme une potion), puis revient à l'endroit quitté par un
//! aller-retour avec l'op 6, comme le bouton de retour : combat, zone de combat, région à niveau limité, aller-retour
//! en région sûre, restrictions de l'objet, métamorphose, monture… les règles de `recovery.rs` et `travel.rs`
//! s'appliquent, le bot n'en contourne aucune.

use super::perception::to_pos;
use crate::info;
use crate::world::travel::{self, ScrollKind};
use crate::world::{loot, recovery, World, WorldCtx, WorldState};
use archbot::world::ScrollView;
use archcore_net::schema;
use archcore_net::{build_packet, decode_packet, Fields};

/// Retour au village (lu à tout moment ou hors combat).
fn is_town(kind: ScrollKind) -> bool {
    matches!(kind, ScrollKind::GoTown | ScrollKind::GoTownNow)
}

/// Parchemins de retour et d'aller-retour portés par le bot `sid`, le village où ils mènent et l'endroit où ramène
/// l'aller-retour lu.
pub fn view(ctx: &WorldCtx, st: &WorldState, sid: u32) -> ScrollView {
    let Some(p) = st.players.get(&sid) else { return ScrollView::default() };
    let mut v = ScrollView::default();
    for it in p.inventory.items.values() {
        match ctx.catalog.get(it.tid).and_then(|d| d.scroll).map(|s| s.kind) {
            Some(k) if is_town(k) => v.town += it.count.max(0) as u32,
            Some(ScrollKind::Roundtrip) => v.roundtrip += it.count.max(0) as u32,
            _ => {}
        }
    }
    if v.town + v.roundtrip > 0 {
        let (x, y, z) = travel::home_village(ctx, p);
        v.village = Some(archbot::world::Pos::new(x as f32, y.unwrap_or(0.0) as f32, z as f32));
    }
    v.return_point = p.return_point.map(to_pos);
    v
}

/// Lit un parchemin de retour (`roundtrip` : un aller-retour) du sac.
pub async fn read(world: &World, st: &mut WorldState, sid: u32, roundtrip: bool) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid) else { return Ok(()) };
    let wanted = |k: ScrollKind| if roundtrip { k == ScrollKind::Roundtrip } else { is_town(k) };
    let Some(it) = p.inventory.items.values().find(|it| ctx.catalog.get(it.tid).and_then(|d| d.scroll).is_some_and(|s| wanted(s.kind))) else {
        return Ok(());
    };
    let name = p.ch.name.clone();
    let label = ctx.catalog.get(it.tid).map(|d| d.name.clone()).unwrap_or_default();
    info!("[archbot] {name} lit un {label} pour sa course");
    let s = &schema::ITEM;
    let packet = decode_packet(s, &build_packet(s, &Fields::new(s).with(0, recovery::USE_ITEM).with(2, it.iid)))?;
    recovery::use_item(ctx, st, sid, &packet, &ctx.catalog).await
}

/// Revient à l'endroit quitté par l'aller-retour (op 6, le bouton de retour du client).
pub async fn back(world: &World, st: &mut WorldState, sid: u32) -> anyhow::Result<()> {
    let Some(p) = st.players.get(&sid) else { return Ok(()) };
    if p.return_point.is_none() {
        return Ok(());
    }
    info!("[archbot] {} revient à son terrain de chasse par l'aller-retour", p.ch.name);
    let s = &schema::ITEM;
    let cid = p.ch.id;
    let packet = decode_packet(s, &build_packet(s, &Fields::new(s).with(0, travel::USE_RETURN_SCROLL).with(4, cid)))?;
    loot::on_item_packet(&world.ctx, st, sid, &packet).await
}
