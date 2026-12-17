//! Quêtes : celles qu'un bot sait remplir, les PNJ qui les donnent et les reprennent, le passage chez eux et le
//! ramassage sur les objets du monde.
//!
//! Une quête convient à un bot si tout ce qu'elle demande est à sa portée : monstres à tuer (`Complete_Monster`,
//! chacun présent dans les points d'apparition), objets à ramasser sur un objet du monde (`Object` / `ObjectItem`,
//! chaque objet du monde connu et abordable), et l'objet à rapporter (`Complete_Item`), s'il y en a un, laissé par un
//! monstre demandé (`DropItem`), ramassé, remis au départ (`Quest_TransItem`) ou vendu en or par un marchand (acheté
//! quand le reste est rempli, juste avant la remise) ou récolté sur les cadavres d'un monstre présent (compétence de
//! récolte et son outil obtenus d'abord : PNJ « Adventurer », puis marchand) ; rien de tout cela pour une quête de
//! messager. Pas d'objet fabriqué ni vendu contre autre chose que de l'or. Le passage rejoue les paquets du client : fenêtre des quêtes
//! du PNJ (AGPMEVENTQUEST op 0), puis prise (AGPMQUEST op 0), remise (op 2, première récompense au choix s'il y en a)
//! ou abandon (op 6) ; le ramassage, l'op 11 sur l'objet du monde (au bout de la barre de 5 s du client, que le bot
//! attend sur place). Niveau, race, classe, quête précédente, journal, portées, objectifs et place dans le sac restent
//! ceux de `world/quests.rs`.
//!
//! Donneurs : les PNJ de quête, et les objets du monde qui portent l'événement de quête (table `quest_object`, lue au
//! démarrage : ArchCore ne les énumère pas) ; un objet se désigne par un EVENT_BASE { type 1, numéro de l'objet, -,
//! 27 }, à 1600 unités au plus.
//!
//! Quêtes personnelles (`Self_Quest`, sans PNJ) : prises et rendues depuis le journal, là où se trouve le bot, comme
//! le client. Elles ouvrent la suite de présentation de chaque village (marchand, forgeron, banquier…) et demandent
//! d'acheter la première armure, rendue avec la récompense.
//!
//! Récolte (`world/product.rs`) : apprise chez un PNJ de production de la catégorie 0 (AGPMEVENTPRODUCT op 0 puis
//! op 2), outil acheté chez un marchand ; sur un cadavre que la compétence récolte à son niveau et qui peut donner
//! l'objet demandé, le lancement de la compétence (AGPMSKILL, comme le client), puis la barre de 5,4 s que le bot
//! attend sur place, puis AGPMPRODUCT op 2. Réussite, objet tiré, réservation du cadavre, portée et outil restent
//! ceux du serveur.

use super::merchant::{approach, approach_at};
use super::perception::to_pos;
use crate::info;
use crate::world::npcs::event_function;
use crate::world::product;
use crate::world::quests::{self as q, QuestTemplate};
use crate::world::{Player, World, WorldCtx, WorldState};
use archbot::world::{CorpseView, Pos, QuestOffer, QuestPurchase, QuestView};
use archcore_net::schema::{self, mini};
use archcore_net::{build_mini, build_packet, decode_packet, Fields};
use std::collections::{HashMap, HashSet};

/// Distance au plus entre le PNJ qui donne une quête et un point d'apparition de chaque monstre demandé, ou chaque
/// objet du monde où ramasser.
const QUEST_AREA: f64 = 30_000.0;
/// La même distance pour un objet du monde d'une quête sans monstre à tuer : un seul aller-retour suffit.
const GATHER_AREA: f64 = 40_000.0;

/// Un PNJ (ou un objet du monde, `object`) qui donne et reprend des quêtes : où l'aborder, son groupe de quêtes.
#[derive(Clone, Debug)]
pub struct Giver {
    pub pos: Pos,
    pub group: u32,
    pub object: Option<u32>,
}

/// Objets du monde qui portent l'événement de quête (table `quest_object`).
pub async fn quest_objects(ctx: &WorldCtx) -> Vec<u32> {
    match ctx.db.world.rows("SELECT object_id FROM quest_object", ()).await {
        Ok(rows) => rows.into_iter().filter_map(|r| r.get::<u32, _>(0)).collect(),
        Err(e) => {
            crate::warn!("[archbot] objets du monde à quêtes illisibles : {e}");
            Vec::new()
        }
    }
}

/// Quêtes personnelles : prises et rendues depuis le journal, sans PNJ (`Self_Quest`).
pub async fn personal_quests(ctx: &WorldCtx) -> Vec<u32> {
    let rows = ctx.db.world.rows("SELECT tid FROM quest_template ORDER BY tid", ()).await.unwrap_or_else(|e| {
        crate::warn!("[archbot] quêtes personnelles illisibles : {e}");
        Vec::new()
    });
    rows.into_iter().filter_map(|r| r.get::<u32, _>(0)).filter(|tid| ctx.quests.get(*tid).is_some_and(|t| t.self_quest)).collect()
}

#[derive(Clone, Debug, Default)]
pub struct QuestBoard {
    pub givers: Vec<Giver>,
    /// Points d'apparition (position, niveau) par modèle de monstre.
    pub spawns: HashMap<u32, Vec<(Pos, i32)>>,
    /// Objets du monde à quêtes : où les aborder.
    pub objects: HashMap<u32, Pos>,
    /// Objets de quête vendus en boutique : où aborder chaque marchand qui les vend.
    pub vendors: HashMap<u32, Vec<Pos>>,
    /// Quêtes qu'un bot sait remplir.
    pub suitable: HashSet<u32>,
    /// Parmi elles, les quêtes personnelles : prises et rendues sur place, depuis le journal.
    pub personal: Vec<u32>,
    /// Objets de quête récoltés sur des cadavres : (monstre présent, niveau de la compétence de récolte où il le donne).
    pub harvest: HashMap<u32, Vec<(u32, u32)>>,
    /// Objets de quête fabriqués (cuisine, alchimie) dont chaque matériau se récolte ou s'achète en or.
    pub crafts: HashSet<u32>,
    /// Par catégorie de production (0 récolte, 1 cuisine, 2 alchimie), PNJ qui l'enseignent ; par outil, marchands qui
    /// le vendent : où les aborder.
    pub teachers: HashMap<i64, Vec<Pos>>,
    pub tool_vendors: HashMap<u32, Vec<Pos>>,
}

/// Ce qu'il reste à réunir pour l'objet d'une quête en cours : objets à récolter, matériaux à acheter (TID, nombre
/// manquant), recette à fabriquer.
#[derive(Default)]
struct Needs<'a> {
    harvest: Vec<u32>,
    buy: Vec<(u32, i64)>,
    recipe: Option<&'a product::Compose>,
}

/// Compétence de production de la catégorie `category` (0 récolte, 1 cuisine, 2 alchimie) et l'outil qu'elle exige.
fn production(ctx: &WorldCtx, category: i64) -> Option<(u32, Option<u32>)> {
    let skill = *ctx.product.skill_of.get(&category)?;
    Some((skill, ctx.product.tools.get(&skill).copied()))
}

/// Compétence de récolte et son outil.
fn collection(ctx: &WorldCtx) -> Option<(u32, Option<u32>)> {
    production(ctx, product::CATEGORY_HUNT)
}

/// Niveau de la compétence de récolte du personnage, s'il l'a apprise.
fn collection_level(ctx: &WorldCtx, p: &Player) -> Option<u32> {
    collection(ctx).and_then(|(skill, _)| p.skills.by_tid(skill)).map(|o| o.level)
}

/// Prix d'apprentissage et niveau de personnage exigé d'une compétence de production (niveau 1 de SKILL_CONST).
fn learn_terms(ctx: &WorldCtx, skill: u32) -> (u64, i32) {
    ctx.skills.get(skill).and_then(|t| t.level(1)).map_or((0, 0), |l| (l.learn_cost.max(0) as u64, l.require_level))
}

/// PNJ de production qui enseigne la catégorie `category` : son événement.
fn teaches(npc: &crate::world::npcs::Npc, category: i64) -> Option<&crate::world::npcs::NpcEvent> {
    npc.events.iter().find(|e| e.function == event_function::PRODUCT && e.param("ProductCategory").and_then(|v| v.trim().parse::<i64>().ok()) == Some(category))
}

/// Ajoute une étape de préparation : où l'aborder (le plus proche de `from`) et son prix ; sans lieu, impossible.
fn add_step(first: &mut Option<Pos>, total: &mut u64, places: Option<&Vec<Pos>>, from: Pos, gold: u64) -> Result<(), ()> {
    let at = places.and_then(|v| v.iter().copied().min_by(|x, y| x.dist2d(from).total_cmp(&y.dist2d(from)))).ok_or(())?;
    first.get_or_insert(at);
    *total += gold;
    Ok(())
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

/// Objets du monde où une quête a encore quelque chose à ramasser : (rang, objet du monde).
pub fn wanted_objects(t: &QuestTemplate, held: impl Fn(u32) -> i64) -> Vec<(usize, u32)> {
    t.gathers.iter().enumerate().filter_map(|(r, g)| g.filter(|g| held(g.item) < g.count).map(|g| (r, g.object))).collect()
}

/// Exemplaires de l'objet `tid` dans le sac.
fn held(p: &Player, tid: u32) -> i64 {
    p.inventory.items.values().filter(|i| i.tid == tid).map(|i| i.count).sum()
}

/// L'objet à rapporter, s'il y en a un, vient de la quête elle-même : laissé par un monstre demandé, ramassé sur un
/// objet du monde, remis au départ (au moins autant) ; sinon il s'achète (`buyable`). Monstres et objets du monde sont
/// vérifiés à part.
pub fn doable(t: &QuestTemplate, buyable: impl Fn(u32) -> bool) -> bool {
    t.item.is_none_or(|(item, n)| from_quest(t, item, n) || buyable(item))
}

/// L'objet `item` (au nombre `n`) vient de la quête elle-même (voir `doable`).
fn from_quest(t: &QuestTemplate, item: u32, n: i64) -> bool {
    t.drops.iter().any(|d| d.item == item) || t.gathers.iter().flatten().any(|g| g.item == item) || t.trans_item.is_some_and(|(given, m)| given == item && m >= n)
}

/// Marge sur le prix d'un objet de quête acheté (taxe de la région).
const PURCHASE_MARGIN: f64 = 1.3;
/// Niveau de recette le plus haut qu'un bot atteint en s'entraînant (fabrications de recettes de son niveau) : au-delà,
/// des milliers de fabrications.
pub const TRAINING_MAX: u32 = 5;

impl QuestBoard {
    pub fn build(ctx: &WorldCtx, st: &WorldState, quest_objects: &[u32], personal: &[u32]) -> Self {
        let mut spawns: HashMap<u32, Vec<(Pos, i32)>> = HashMap::new();
        for m in st.monsters.monsters.iter().filter(|m| m.owner.is_none() && m.spawn_id != 0 && st.monsters.attackable(m)) {
            spawns.entry(m.tid).or_default().push((to_pos(m.home), m.level as i32));
        }
        let mut givers = Vec::new();
        let mut objects: HashMap<u32, Pos> = HashMap::new();
        let mut suitable = HashSet::new();
        // Donneurs : PNJ de quête, puis objets du monde à quêtes (où les aborder, groupe, objet).
        let mut sources: Vec<(Pos, u32, Option<u32>)> = Vec::new();
        for npc in &ctx.npcs.npcs {
            let Some(ev) = npc.events.iter().find(|e| e.function == event_function::QUEST) else { continue };
            let Some(group) = ev.param("QuestGroupID").and_then(|g| g.trim().parse::<u32>().ok()) else { continue };
            if let Some(pos) = approach(ctx, npc) {
                sources.push((pos, group, None));
            }
        }
        for &id in quest_objects {
            // (Beaucoup d'objets à quêtes ne servent qu'au ramassage : groupe sans quête à donner ni à reprendre.)
            if let Some((group, at)) = ctx.quests.object(id).filter(|(g, _)| ctx.quests.group(*g).is_some_and(|(give, confirm)| !give.is_empty() || !confirm.is_empty())) {
                if let Some(pos) = approach_at(ctx, at) {
                    sources.push((pos, group, Some(id)));
                }
            }
        }
        // Objets à rapporter qui ne viennent pas de la quête : achetables s'ils se vendent en or quelque part.
        // (Quêtes données par un PNJ de quête ou un objet du monde : celles que les bots peuvent prendre.) Avec eux, les
        // matériaux de leur recette, s'ils se fabriquent.
        let quest_items: HashSet<u32> = sources
            .iter()
            .filter_map(|(_, g, _)| ctx.quests.group(*g).map(|(give, _)| give.clone()))
            .flatten()
            .chain(personal.iter().copied())
            .filter_map(|tid| ctx.quests.get(tid))
            .filter_map(|t| t.item.filter(|(item, n)| !from_quest(t, *item, *n)).map(|(item, _)| item))
            .collect();
        let mut wanted = quest_items.clone();
        for item in &quest_items {
            if let Some(c) = ctx.product.composes.get(item) {
                wanted.extend(c.materials.iter().map(|(m, _)| *m));
            }
        }
        // Et ceux des recettes d'entraînement possibles.
        for c in ctx.product.composes.values().filter(|c| c.title_tid == 0 && c.category != product::CATEGORY_HUNT && c.item_level < TRAINING_MAX) {
            wanted.extend(c.materials.iter().map(|(m, _)| *m));
        }
        let mut vendors: HashMap<u32, Vec<Pos>> = HashMap::new();
        for (item, at) in super::merchant::vendors(ctx, &wanted) {
            vendors.entry(item).or_default().push(at);
        }
        // Production : PNJ qui enseignent chaque catégorie, marchands de chaque outil. Sans l'un ou l'autre, la
        // catégorie ne sert pas.
        let (mut teachers, mut tool_vendors): (HashMap<i64, Vec<Pos>>, HashMap<u32, Vec<Pos>>) = (HashMap::new(), HashMap::new());
        for (&category, &skill) in &ctx.product.skill_of {
            let at: Vec<Pos> = ctx.npcs.npcs.iter().filter(|n| teaches(n, category).is_some()).filter_map(|n| approach(ctx, n)).collect();
            if !at.is_empty() {
                teachers.insert(category, at);
            }
            if let Some(&tool) = ctx.product.tools.get(&skill) {
                let at: Vec<Pos> = super::merchant::vendors(ctx, &HashSet::from([tool])).into_iter().map(|(_, at)| at).collect();
                if !at.is_empty() {
                    tool_vendors.insert(tool, at);
                }
            }
        }
        let ready = |category: i64| production(ctx, category).is_some_and(|(_, tool)| teachers.contains_key(&category) && tool.is_none_or(|t| tool_vendors.contains_key(&t)));
        // Récolte : objets que donnent les cadavres des monstres présents, au niveau de compétence le plus bas.
        let mut harvest: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
        if let Some((skill, _)) = collection(ctx).filter(|_| ready(product::CATEGORY_HUNT)) {
            for (monster, g) in ctx.product.gather.iter().filter(|(m, g)| g.skill_tid == skill && spawns.contains_key(m)) {
                for ((_, level), items) in ctx.product.results.iter().filter(|((set, _), _)| *set == g.item_set) {
                    for (item, _) in items.iter().filter(|(_, w)| *w > 0) {
                        let list = harvest.entry(*item).or_default();
                        match list.iter_mut().find(|(m, _)| m == monster) {
                            Some(e) => e.1 = e.1.min(*level),
                            None => list.push((*monster, *level)),
                        }
                    }
                }
            }
        }
        // Fabrication : recette sans titre, catégorie enseignée et son outil vendu, chaque matériau récolté ou acheté.
        let crafts: HashSet<u32> = quest_items
            .iter()
            .copied()
            .filter(|item| !vendors.contains_key(item) && !harvest.contains_key(item))
            .filter(|item| {
                ctx.product.composes.get(item).is_some_and(|c| {
                    c.title_tid == 0 && c.category != product::CATEGORY_HUNT && c.item_level <= TRAINING_MAX && ready(c.category) && c.materials.iter().all(|(m, _)| vendors.contains_key(m) || harvest.contains_key(m))
                })
            })
            .collect();
        let offered = sources.iter().filter_map(|(_, g, _)| ctx.quests.group(*g)).flat_map(|(give, _)| give);
        for tid in offered.chain(personal) {
            let Some(t) = ctx.quests.get(*tid).filter(|t| doable(t, |i| vendors.contains_key(&i) || harvest.contains_key(&i) || crafts.contains(&i))) else { continue };
            if !t.hunts.iter().flatten().all(|h| spawns.contains_key(&h.monster)) {
                continue;
            }
            let mut reachable = true;
            for g in t.gathers.iter().flatten() {
                if !objects.contains_key(&g.object) {
                    match ctx.quests.object(g.object).and_then(|(_, at)| approach_at(ctx, at)) {
                        Some(at) => {
                            objects.insert(g.object, at);
                        }
                        None => reachable = false,
                    }
                }
            }
            if reachable {
                suitable.insert(*tid);
            }
        }
        for (pos, group, object) in sources {
            if ctx.quests.group(group).is_some() {
                givers.push(Giver { pos, group, object });
            }
        }
        let personal = personal.iter().copied().filter(|tid| suitable.contains(tid)).collect();
        QuestBoard { givers, spawns, objects, vendors, suitable, personal, harvest, crafts, teachers, tool_vendors }
    }

    /// L'objet à rapporter (`item`, au nombre `n`) se récolte : il ne vient pas de la quête et ne s'achète pas en or.
    fn harvested(&self, t: &QuestTemplate, item: u32, n: i64) -> bool {
        !from_quest(t, item, n) && !self.vendors.contains_key(&item) && self.harvest.contains_key(&item)
    }

    /// Monstres dont les cadavres donnent `item` à ce niveau de la compétence de récolte.
    fn harvest_monsters(&self, item: u32, level: u32) -> Vec<u32> {
        self.harvest.get(&item).map(|v| v.iter().filter(|(_, lv)| *lv <= level).map(|(m, _)| *m).collect()).unwrap_or_default()
    }

    /// L'objet à rapporter (`item`, au nombre `n`) se fabrique : il ne vient pas de la quête, ne s'achète pas en or et ne
    /// se récolte pas ; sa recette.
    fn recipe<'a>(&self, ctx: &'a WorldCtx, t: &QuestTemplate, item: u32, n: i64) -> Option<&'a product::Compose> {
        (!from_quest(t, item, n) && self.crafts.contains(&item)).then(|| ctx.product.composes.get(&item)).flatten()
    }

    /// Recette à fabriquer maintenant pour la recette visée `c` : elle-même si la compétence (niveau 1 tant qu'elle n'est
    /// pas apprise) l'atteint ; sinon, jusqu'à `TRAINING_MAX`, une recette d'entraînement de son niveau ; à défaut, `c`
    /// (que la préparation refusera).
    fn craft_now<'a>(&self, ctx: &'a WorldCtx, p: &Player, c: &'a product::Compose) -> &'a product::Compose {
        let level = production(ctx, c.category).and_then(|(skill, _)| p.skills.by_tid(skill)).map_or(1, |o| o.level);
        if c.item_level <= level || c.item_level > TRAINING_MAX {
            return c;
        }
        self.training(ctx, p, c.category, level).unwrap_or(c)
    }

    /// Recette d'entraînement de la catégorie `category` au niveau de compétence `level` : sans titre, de ce niveau au
    /// plus, chaque matériau acheté en or ou récolté au niveau de récolte du personnage ; celle à laquelle il manque le
    /// moins de matériaux à récolter (le butin de récolte est tiré au hasard : on fabrique avec ce qui est tombé), puis
    /// une recette déjà apprise, puis la moins chère.
    fn training<'a>(&self, ctx: &'a WorldCtx, p: &Player, category: i64, level: u32) -> Option<&'a product::Compose> {
        let hl = collection_level(ctx, p).unwrap_or(1);
        ctx.product
            .composes
            .values()
            .filter(|c| c.category == category && c.title_tid == 0 && c.item_level <= level)
            .filter(|c| c.materials.iter().all(|(m, _)| self.vendors.contains_key(m) || !self.harvest_monsters(*m, hl).is_empty()))
            .min_by_key(|c| {
                let harvested: i64 = c.materials.iter().filter(|(m, _)| !self.vendors.contains_key(m)).map(|(m, k)| (*k - held(p, *m)).max(0)).sum();
                (harvested, !p.recipes.contains(&c.result_tid), c.price, c.result_tid)
            })
    }

    /// Ce qu'il reste à réunir pour l'objet de la quête `t` : rien s'il est dans le sac ; lui-même à récolter ; ou, pour
    /// une fabrication, les matériaux d'une fabrication pas encore dans le sac (récoltés ou achetés).
    fn needs<'a>(&self, ctx: &'a WorldCtx, p: &Player, t: &QuestTemplate) -> Needs<'a> {
        let mut out = Needs::default();
        let Some((item, n)) = t.item.filter(|(item, n)| held(p, *item) < *n) else { return out };
        if self.harvested(t, item, n) {
            out.harvest.push(item);
        } else if let Some(c) = self.recipe(ctx, t, item, n).map(|c| self.craft_now(ctx, p, c)) {
            for &(m, k) in &c.materials {
                let miss = k - held(p, m);
                if miss > 0 {
                    if self.vendors.contains_key(&m) {
                        out.buy.push((m, miss));
                    } else {
                        out.harvest.push(m);
                    }
                }
            }
            out.recipe = Some(c);
        }
        out
    }

    /// Objets à récolter pour les quêtes en cours du personnage (pas encore réunis).
    fn harvest_needs(&self, ctx: &WorldCtx, p: &Player) -> Vec<u32> {
        p.quests
            .active
            .iter()
            .filter(|a| self.suitable.contains(&a.tid))
            .filter_map(|a| ctx.quests.get(a.tid))
            .flat_map(|t| self.needs(ctx, p, t).harvest)
            .collect()
    }

    /// Modèles des monstres à chasser pour récolter ce que demandent les quêtes en cours du personnage.
    pub fn harvest_wanted(&self, ctx: &WorldCtx, p: &Player) -> HashSet<u32> {
        let level = collection_level(ctx, p).unwrap_or(1);
        self.harvest_needs(ctx, p).into_iter().flat_map(|item| self.harvest_monsters(item, level)).collect()
    }

    /// Ce qu'il manque pour récolter ou fabriquer l'objet de la quête `t`, et où l'obtenir : compétence de récolte et son
    /// outil s'il reste à récolter ; compétence de la fabrication et sa recette (même PNJ), puis son outil. Rend le lieu de
    /// la première étape et le prix de toutes (marge de la taxe comprise), rien s'il ne manque rien ; une erreur si une
    /// étape est impossible (niveau du personnage trop bas pour apprendre, niveau de compétence trop bas pour la
    /// recette, aucun lieu).
    fn prep(&self, ctx: &WorldCtx, p: &Player, from: Pos, t: &QuestTemplate) -> Result<Option<QuestPurchase>, ()> {
        let nd = self.needs(ctx, p, t);
        let mut categories = Vec::new();
        if !nd.harvest.is_empty() {
            categories.push(product::CATEGORY_HUNT);
        }
        if let Some(c) = nd.recipe {
            categories.push(c.category);
        }
        let (mut first, mut total) = (None, 0u64);
        for category in categories {
            let (skill, tool) = production(ctx, category).ok_or(())?;
            let recipe = nd.recipe.filter(|_| category != product::CATEGORY_HUNT);
            match p.skills.by_tid(skill) {
                None => {
                    let (cost, level) = learn_terms(ctx, skill);
                    if p.ch.level < level || recipe.is_some_and(|c| c.item_level > 1) {
                        return Err(());
                    }
                    add_step(&mut first, &mut total, self.teachers.get(&category), from, cost + recipe.map_or(0, |c| c.price.max(0) as u64))?;
                }
                Some(o) => {
                    if let Some(c) = recipe {
                        if o.level < c.item_level {
                            return Err(());
                        }
                        if !p.recipes.contains(&c.result_tid) {
                            add_step(&mut first, &mut total, self.teachers.get(&category), from, c.price.max(0) as u64)?;
                        }
                    }
                }
            }
            if let Some(tool) = tool.filter(|t| held(p, *t) == 0) {
                let price = super::merchant::gold_price(ctx, tool).ok_or(())?.max(0) as u64;
                add_step(&mut first, &mut total, self.tool_vendors.get(&tool), from, price)?;
            }
        }
        Ok(first.map(|at| QuestPurchase { at, cost: (total as f64 * PURCHASE_MARGIN).ceil() as u64 }))
    }

    /// Cadavre le plus proche (à `radius` unités) que le personnage peut récolter maintenant pour une quête en cours :
    /// compétence apprise et outil dans le sac, cadavre d'un monstre qui donne un objet demandé à son niveau, que le
    /// serveur laisse récolter.
    pub fn corpse(&self, ctx: &WorldCtx, st: &WorldState, sid: u32, radius: f64, now: std::time::Instant) -> Option<CorpseView> {
        let p = st.players.get(&sid)?;
        let (skill, tool) = collection(ctx)?;
        let level = p.skills.by_tid(skill)?.level;
        if tool.is_some_and(|t| held(p, t) == 0) {
            return None;
        }
        let needs = self.harvest_needs(ctx, p);
        if needs.is_empty() {
            return None;
        }
        let class = p.factors.ftype[2];
        let pos = p.ch.pos();
        st.monsters
            .near(pos, radius)
            .filter(|m| product::is_corpse(m) && st.monsters.stats_of(m.tid).is_attackable())
            .filter(|m| {
                ctx.product.gather.get(&m.tid).is_some_and(|g| {
                    g.skill_tid == skill
                        && (1..=4).contains(&class)
                        && g.classes & (1 << class) != 0
                        && ctx.product.results(g.item_set, level).is_some_and(|list| list.iter().any(|(i, w)| *w > 0 && needs.contains(i)))
                })
            })
            .filter(|m| product::may_harvest(st, sid, m.cid, now))
            .min_by(|a, b| crate::world::combat::dist2d(a.pos, pos).total_cmp(&crate::world::combat::dist2d(b.pos, pos)))
            .map(|m| CorpseView { id: m.cid, pos: to_pos(m.pos) })
    }

    /// Point d'apparition du monstre `tid` le plus proche de `from`.
    fn nearest_spawn(&self, tid: u32, from: Pos) -> Option<(Pos, i32)> {
        self.spawns.get(&tid)?.iter().copied().min_by(|a, b| a.0.dist2d(from).total_cmp(&b.0.dist2d(from)))
    }

    /// Où aborder le PNJ le plus proche de `from` qui reprend la quête `tid` ; `from` pour une quête personnelle.
    fn turn_in(&self, ctx: &WorldCtx, tid: u32, from: Pos) -> Option<Pos> {
        if self.personal.contains(&tid) {
            return Some(from);
        }
        self.givers
            .iter()
            .filter(|g| ctx.quests.group(g.group).is_some_and(|(_, confirm)| confirm.contains(&tid)))
            .map(|g| g.pos)
            .min_by(|x, y| x.dist2d(from).total_cmp(&y.dist2d(from)))
    }

    /// Quêtes en cours du personnage qu'un bot sait remplir : objectifs remplis, PNJ le plus proche qui la reprend,
    /// coin le plus proche où chasser ce qu'il reste, objet du monde le plus proche où ramasser ce qu'il reste.
    pub fn views(&self, ctx: &WorldCtx, p: &Player) -> Vec<QuestView> {
        let from = to_pos(p.ch.pos());
        let nearest = |v: Vec<Pos>| v.into_iter().min_by(|x, y| x.dist2d(from).total_cmp(&y.dist2d(from)));
        p.quests
            .active
            .iter()
            .filter(|a| self.suitable.contains(&a.tid))
            .filter_map(|a| {
                let t = ctx.quests.get(a.tid)?;
                let done = t.objectives_met(a, |i| held(p, i));
                // Objet à récolter (lui-même ou un matériau de sa recette) : les monstres qui le donnent au niveau de la
                // compétence comptent parmi ceux à chasser.
                let nd = self.needs(ctx, p, t);
                let mut hunted = wanted_monsters(t, a, |i| held(p, i));
                let level = collection_level(ctx, p).unwrap_or(1);
                for item in &nd.harvest {
                    hunted.extend(self.harvest_monsters(*item, level));
                }
                let area = nearest(hunted.into_iter().filter_map(|m| self.nearest_spawn(m, from)).map(|(pos, _)| pos).collect());
                let prep = if nd.harvest.is_empty() && nd.recipe.is_none() { Ok(None) } else { self.prep(ctx, p, from, t) };
                let harvest_prep = prep.ok().flatten();
                // Fabrication possible : matériaux dans le sac, compétence, recette et outil en main.
                let craft = nd.recipe.is_some() && nd.harvest.is_empty() && nd.buy.is_empty() && prep == Ok(None);
                let gather = nearest(wanted_objects(t, |i| held(p, i)).into_iter().filter_map(|(_, o)| self.objects.get(&o).copied()).collect());
                // Objet à acheter, quand le reste est rempli : le marchand le plus proche et le prix, marge comprise.
                let purchase = t.item.filter(|(item, n)| !done && !from_quest(t, *item, *n) && held(p, *item) < *n).and_then(|(item, n)| {
                    let rest = QuestTemplate { item: None, ..t.clone() };
                    rest.objectives_met(a, |i| held(p, i)).then_some(())?;
                    let at = nearest(self.vendors.get(&item)?.clone())?;
                    let price = super::merchant::gold_price(ctx, item)?;
                    Some(QuestPurchase { at, cost: ((n - held(p, item)) as f64 * price as f64 * PURCHASE_MARGIN).ceil() as u64 })
                });
                // Matériaux de la recette vendus en or : le marchand le plus proche qui vend le premier, et leur prix.
                let purchase = purchase.or_else(|| {
                    let (m, _) = nd.buy.first()?;
                    let at = nearest(self.vendors.get(m)?.clone())?;
                    let gold: f64 = nd.buy.iter().map(|(m, k)| super::merchant::gold_price(ctx, *m).unwrap_or(0) as f64 * *k as f64).sum();
                    Some(QuestPurchase { at, cost: (gold * PURCHASE_MARGIN).ceil() as u64 })
                });
                // Expérience des compétences de la fabrication et de la récolte : elle monte pendant un entraînement (une
                // fabrication, ou une récolte de ses matériaux).
                let exp = |category: i64| production(ctx, category).and_then(|(skill, _)| p.skills.by_tid(skill)).map_or(0, |o| o.exp as u64);
                let progress = nd.recipe.map_or(0, |c| exp(c.category) + exp(product::CATEGORY_HUNT));
                Some(QuestView { id: a.tid, done, turn_in: self.turn_in(ctx, a.tid, from), area, gather, purchase, harvest_prep, craft, progress })
            })
            .collect()
    }

    /// La quête `t`, donnée en `at`, convient-elle au personnage (voir `offer`) : la distance du plus lointain des lieux
    /// où elle mène, ou rien.
    fn reach(&self, ctx: &WorldCtx, p: &Player, at: Pos, max: f64, above: i32, t: &QuestTemplate) -> Option<f64> {
        let (level, race, class) = (p.ch.level, p.factors.ftype[0] as i64, p.factors.ftype[2] as i64);
        if t.refusal(level, race, class, &p.quests).is_some() {
            return None;
        }
        let gather_area = if t.hunts.iter().flatten().next().is_none() && t.drops.is_empty() { GATHER_AREA } else { QUEST_AREA };
        let mut far = self.turn_in(ctx, t.tid, at).map(|c| c.dist2d(at)).filter(|d| *d <= max)?;
        for h in t.hunts.iter().flatten() {
            let (spawn, lv) = self.nearest_spawn(h.monster, at)?;
            let d = spawn.dist2d(at);
            if d > QUEST_AREA || lv > level + above {
                return None;
            }
            far = far.max(d);
        }
        for o in t.gathers.iter().flatten() {
            let d = self.objects.get(&o.object)?.dist2d(at);
            if d > gather_area {
                return None;
            }
            far = far.max(d);
        }
        // Objet à récolter ou à fabriquer : chaque objet à récolter (lui-même, ou un matériau) donné par un
        // monstre au niveau de la compétence, présent dans la zone de la quête et pas trop fort ; chaque
        // matériau à acheter vendu à `max` au plus du PNJ ; ce qu'il manque (compétences, recette, outils)
        // possible, à `max` au plus du PNJ, et le tout payable.
        let nd = self.needs(ctx, p, t);
        if !nd.harvest.is_empty() || nd.recipe.is_some() {
            let lv = collection_level(ctx, p).unwrap_or(1);
            for item in &nd.harvest {
                let mut best: Option<f64> = None;
                for m in self.harvest_monsters(*item, lv) {
                    if let Some((spawn, _)) = self.nearest_spawn(m, at).filter(|(s, slv)| s.dist2d(at) <= QUEST_AREA && *slv <= level + above) {
                        best = Some(best.map_or(spawn.dist2d(at), |b| b.min(spawn.dist2d(at))));
                    }
                }
                far = far.max(best?);
            }
            let mut gold = 0.0;
            for (m, k) in &nd.buy {
                let d = self.vendors.get(m)?.iter().map(|v| v.dist2d(at)).min_by(|a, b| a.total_cmp(b))?;
                if d > max {
                    return None;
                }
                gold += super::merchant::gold_price(ctx, *m)? as f64 * *k as f64 * PURCHASE_MARGIN;
                far = far.max(d);
            }
            let prep = self.prep(ctx, p, at, t).ok()?;
            if prep.is_some_and(|pr| pr.at.dist2d(at) > max) || (p.ch.money as f64) < gold + prep.map_or(0, |pr| pr.cost) as f64 {
                return None;
            }
            return Some(far);
        }
        // Objet à acheter : un marchand à `max` au plus du PNJ, et de quoi le payer.
        if let Some((item, n)) = t.item.filter(|(item, n)| !from_quest(t, *item, *n) && held(p, *item) < *n) {
            let d = self.vendors.get(&item)?.iter().map(|v| v.dist2d(at)).min_by(|a, b| a.total_cmp(b))?;
            let price = super::merchant::gold_price(ctx, item)?;
            if d > max || (p.ch.money as f64) < n as f64 * price as f64 * PURCHASE_MARGIN {
                return None;
            }
            far = far.max(d);
        }
        Some(far)
    }

    /// Quête à proposer au personnage : chez le PNJ le plus proche (à `max` unités au plus) qui en donne une qu'il peut
    /// prendre, qu'un PNJ reprend à `max` au plus de lui ; chaque monstre demandé apparaît à `QUEST_AREA` au plus du
    /// PNJ et n'a pas plus de `above` niveaux de plus que le personnage (plus faible, il compte : début d'une suite de
    /// quêtes) ; chaque objet du monde où ramasser est à `QUEST_AREA` au plus du PNJ. À ce PNJ, la quête dont le plus
    /// lointain de ces points est le plus proche. Une quête personnelle qui convient passe avant : elle se prend sur
    /// place.
    pub fn offer(&self, ctx: &WorldCtx, p: &Player, max: f64, above: i32) -> Option<QuestOffer> {
        let from = to_pos(p.ch.pos());
        let mine = self.personal.iter().filter_map(|tid| Some((self.reach(ctx, p, from, max, above, ctx.quests.get(*tid)?)?, *tid)));
        if let Some((_, id)) = mine.min_by(|a, b| a.0.total_cmp(&b.0)) {
            return Some(QuestOffer { id, giver: from });
        }
        let mut near: Vec<&Giver> = self.givers.iter().filter(|g| g.pos.dist2d(from) <= max).collect();
        near.sort_by(|a, b| a.pos.dist2d(from).total_cmp(&b.pos.dist2d(from)));
        for g in near {
            let Some((give, _)) = ctx.quests.group(g.group) else { continue };
            let best = give
                .iter()
                .filter(|tid| self.suitable.contains(tid))
                .filter_map(|tid| ctx.quests.get(*tid))
                .filter_map(|t| Some((self.reach(ctx, p, g.pos, max, above, t)?, t.tid)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, id)) = best {
                return Some(QuestOffer { id, giver: g.pos });
            }
        }
        None
    }
}

/// Ramassage : sur l'objet du monde le plus proche du personnage (à portée) où la quête `tid` a encore quelque chose
/// à prendre, l'op 11 du client.
pub async fn gather(world: &World, st: &mut WorldState, sid: u32, tid: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead) else { return Ok(()) };
    let (cid, name) = (p.ch.id, p.ch.name.clone());
    let Some(t) = ctx.quests.get(tid).filter(|_| p.quests.active(tid).is_some()) else { return Ok(()) };
    let at = p.ch.pos();
    let reach = crate::world::npc_events::range::QUEST;
    let Some((rank, object)) = wanted_objects(t, |i| held(p, i))
        .into_iter()
        .filter_map(|(r, o)| ctx.quests.object(o).map(|(_, pos)| (r, o, crate::world::combat::dist2d(pos, at))))
        .filter(|(_, _, d)| *d <= reach)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(r, o, _)| (r, o))
    else {
        info!("[archbot] {name} : aucun objet du monde à portée pour la quête « {} »", t.name);
        return Ok(());
    };
    let base = build_mini(&mini::EVENT_BASE, &Fields::new(&mini::EVENT_BASE).with(0, crate::world::npcs::BASE_TYPE_OBJECT).with(1, object).with(3, event_function::QUEST));
    let s = &schema::QUEST;
    let before = held(p, t.gathers[rank].map(|g| g.item).unwrap_or(0));
    q::on_packet(ctx, st, sid, &quest_packet(Fields::new(s).with(0, q::op::GATHER).with(1, cid).with(2, base).with(4, tid).with(5, rank as i64))?).await?;
    let after = st.players.get(&sid).map_or(before, |p| held(p, t.gathers[rank].map(|g| g.item).unwrap_or(0)));
    crate::debug!("[archbot] {name} ramasse pour « {} » sur l'objet du monde {object} : {before} → {after}", t.name);
    Ok(())
}

/// Achat pour la quête `tid`, chez le marchand à portée : l'objet à rapporter s'il se vend en or, sinon les matériaux
/// de sa recette qui se vendent en or et manquent encore.
pub async fn buy(world: &World, st: &mut WorldState, board: Option<&QuestBoard>, sid: u32, tid: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead && p.quests.active(tid).is_some()) else { return Ok(()) };
    let Some(t) = ctx.quests.get(tid) else { return Ok(()) };
    let Some((item, n)) = t.item else { return Ok(()) };
    let missing = n - held(p, item);
    if missing <= 0 {
        return Ok(());
    }
    let materials = board.map(|b| b.needs(ctx, p, t).buy).unwrap_or_default();
    if materials.is_empty() {
        super::merchant::buy_item(world, st, sid, item, missing).await?;
    }
    for (m, k) in materials {
        super::merchant::buy_item(world, st, sid, m, k).await?;
    }
    Ok(())
}

/// Préparation à la récolte ou à la fabrication pour la quête `tid` : chez le PNJ de production à portée, la fenêtre
/// puis l'apprentissage de la compétence qui manque et l'achat de la recette, comme le client ; chez un marchand à
/// portée, l'achat des outils qui manquent.
pub async fn prepare(world: &World, st: &mut WorldState, board: Option<&QuestBoard>, sid: u32, tid: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let (Some(board), Some(t)) = (board, ctx.quests.get(tid)) else { return Ok(()) };
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead && p.quests.active(tid).is_some()) else { return Ok(()) };
    let nd = board.needs(ctx, p, t);
    let recipe = nd.recipe.map(|c| (c.category, c.result_tid, c.name.clone()));
    let mut categories = Vec::new();
    if !nd.harvest.is_empty() {
        categories.push(product::CATEGORY_HUNT);
    }
    if let Some((category, ..)) = recipe {
        categories.push(category);
    }
    let (cid, name, at) = (p.ch.id, p.ch.name.clone(), p.ch.pos());
    let s = &schema::EVENT_PRODUCT;
    for category in categories {
        let Some((skill, tool)) = production(ctx, category) else { continue };
        let skill_name = ctx.skills.get(skill).map(|t| t.name.clone()).unwrap_or_else(|| skill.to_string());
        let near = ctx
            .npcs
            .npcs
            .iter()
            .filter_map(|n| teaches(n, category).map(|e| (n, e)))
            .map(|(n, e)| (crate::world::combat::dist2d(n.pos, at), n, e))
            .filter(|(d, ..)| *d <= crate::world::npc_events::range::PRODUCT)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, npc, ev)) = near {
            let base = build_mini(&mini::EVENT_BASE, &Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(2, ev.event_id).with(3, event_function::PRODUCT));
            let mut steps = vec![Fields::new(s).with(0, product::event_op::REQUEST).with(1, base.clone()).with(2, cid)];
            let knows = |st: &WorldState| st.players.get(&sid).is_some_and(|p| p.skills.by_tid(skill).is_some());
            let learn = !knows(st);
            if learn {
                steps.push(Fields::new(s).with(0, product::event_op::LEARN_SKILL).with(1, base.clone()).with(2, cid).with(3, skill));
            }
            for f in steps {
                product::on_event(ctx, st, sid, &decode_packet(s, &build_packet(s, &f))?).await?;
            }
            if learn {
                info!("[archbot] {name} {} {skill_name} chez {}", if knows(st) { "apprend" } else { "ne peut pas apprendre" }, npc.name);
            }
            // Recette de la fabrication, au même PNJ, la compétence apprise.
            if let Some((_, result, ref rname)) = recipe.as_ref().filter(|(c, ..)| *c == category && category != product::CATEGORY_HUNT).cloned() {
                if knows(st) && !st.players.get(&sid).is_some_and(|p| p.recipes.contains(&result)) {
                    let f = Fields::new(s).with(0, product::event_op::BUY_COMPOSE).with(1, base).with(2, cid).with(3, result);
                    product::on_event(ctx, st, sid, &decode_packet(s, &build_packet(s, &f))?).await?;
                    let ok = st.players.get(&sid).is_some_and(|p| p.recipes.contains(&result));
                    info!("[archbot] {name} {} la recette {rname} chez {}", if ok { "achète" } else { "ne peut pas acheter" }, npc.name);
                }
            }
        }
        // Outil : chez un marchand à portée (l'achat est journalisé par `buy_item`).
        if let Some(t) = tool.filter(|t| st.players.get(&sid).is_some_and(|p| held(p, *t) == 0)) {
            super::merchant::buy_item(world, st, sid, t, 1).await?;
        }
    }
    Ok(())
}

/// Fabrication de l'objet de la quête `tid` : AGPMPRODUCT op 0 (compétence de la recette, recette, sans objet
/// recette), comme la fenêtre de fabrication du client. Le serveur vérifie recette, niveau, outil et matériaux, et tire
/// la réussite (matériaux consommés dans les deux cas).
pub async fn craft(world: &World, st: &mut WorldState, board: Option<&QuestBoard>, sid: u32, tid: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let (Some(board), Some(t)) = (board, ctx.quests.get(tid)) else { return Ok(()) };
    let Some(p) = st.players.get(&sid).filter(|p| p.in_game && !p.dead && p.quests.active(tid).is_some()) else { return Ok(()) };
    let Some(c) = board.needs(ctx, p, t).recipe else { return Ok(()) };
    let Some(owned) = production(ctx, c.category).and_then(|(skill, _)| p.skills.by_tid(skill)).copied() else { return Ok(()) };
    let skill = owned.id;
    if let Some((item, _)) = t.item.filter(|(item, _)| *item != c.result_tid) {
        let goal = ctx.product.composes.get(&item).map_or(0, |g| g.item_level);
        info!("[archbot] {} s'entraîne : {} (compétence au niveau {}, {} d'expérience ; recette visée au niveau {goal})", p.ch.name, c.name, owned.level, owned.exp);
    }
    let s = &schema::PRODUCT;
    let f = Fields::new(s).with(0, product::op::COMPOSE).with(1, p.ch.id).with(2, skill).with(3, c.result_tid).with(4, 0);
    product::on_packet(ctx, st, sid, &decode_packet(s, &build_packet(s, &f))?).await
}

/// Lancement de la récolte du cadavre `corpse` : la compétence de récolte, comme le client (le serveur vérifie
/// cadavre, outil et réservation, et réserve le cadavre au bot).
pub fn harvest_begin(world: &World, st: &mut WorldState, sid: u32, corpse: u32) {
    let ctx = &world.ctx;
    let Some((skill, _)) = collection(ctx) else { return };
    let Some(id) = st.players.get(&sid).filter(|p| p.in_game && !p.dead).and_then(|p| p.skills.by_tid(skill)).map(|o| o.id) else { return };
    crate::world::skills::start_cast(ctx, st, sid, id, corpse, false, None);
}

/// Fin de la barre de récolte : AGPMPRODUCT op 2 sur le cadavre, comme le client.
pub async fn harvest_end(world: &World, st: &mut WorldState, sid: u32, corpse: u32) -> anyhow::Result<()> {
    let ctx = &world.ctx;
    let Some((skill, _)) = collection(ctx) else { return Ok(()) };
    let Some((cid, id)) = st.players.get(&sid).filter(|p| p.in_game && !p.dead).and_then(|p| p.skills.by_tid(skill).map(|o| (p.ch.id, o.id))) else { return Ok(()) };
    let s = &schema::PRODUCT;
    let f = Fields::new(s).with(0, product::op::GATHER).with(1, cid).with(2, id).with(3, corpse);
    product::on_packet(ctx, st, sid, &decode_packet(s, &build_packet(s, &f))?).await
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
/// Donneur à portée : un PNJ (son rang dans le registre) ou un objet du monde (son numéro).
enum Source {
    Npc(usize),
    Object(u32),
}

fn giver_near(ctx: &WorldCtx, st: &WorldState, board: Option<&QuestBoard>, sid: u32, tid: u32, give: bool) -> Option<Source> {
    let p = st.players.get(&sid)?;
    let at = p.ch.pos();
    let has = |group: u32| ctx.quests.group(group).is_some_and(|(offered, confirmed)| (if give { offered } else { confirmed }).contains(&tid));
    let reach = crate::world::npc_events::range::QUEST;
    let npc = ctx
        .npcs
        .npcs
        .iter()
        .enumerate()
        .filter_map(|(i, npc)| {
            let ev = npc.events.iter().find(|e| e.function == event_function::QUEST)?;
            let group = ev.param("QuestGroupID")?.trim().parse::<u32>().ok()?;
            has(group).then_some(())?;
            let d = crate::world::combat::dist2d(npc.pos, at);
            (d <= reach).then_some((d, Source::Npc(i)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let object = board.into_iter().flat_map(|b| b.givers.iter()).filter_map(|g| {
        let id = g.object?;
        let (group, pos) = ctx.quests.object(id)?;
        has(group).then_some(())?;
        // Un peu de marge sous la portée : la position du bot avance entre deux tours.
        let d = crate::world::combat::dist2d(pos, at);
        (d <= reach - 100.0).then_some((d, Source::Object(id)))
    }).min_by(|a, b| a.0.total_cmp(&b.0));
    match (npc, object) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a.1 } else { b.1 }),
        (a, b) => a.or(b).map(|x| x.1),
    }
}

/// Prise (`Accept`), remise (`Complete`) ou abandon (`Abandon`) d'une quête.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Accept,
    Complete,
    Abandon,
}

/// Passage chez le PNJ à portée (ou abandon depuis le journal) ; rien si aucun PNJ n'est à portée.
pub async fn act(world: &World, st: &mut WorldState, board: Option<&QuestBoard>, sid: u32, tid: u32, step: Step) -> anyhow::Result<()> {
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
    // Quête personnelle : depuis le journal, sans PNJ.
    if ctx.quests.get(tid).is_some_and(|t| t.self_quest) {
        let done = step == Step::Complete;
        if !done && p.quests.active(tid).is_some() {
            return Ok(());
        }
        let ask = Fields::new(s).with(0, if done { q::op::COMPLETE } else { q::op::ACCEPT }).with(1, cid).with(4, tid);
        q::on_packet(ctx, st, sid, &quest_packet(if done { ask.with(7, -1) } else { ask })?).await?;
        let ok = st.players.get(&sid).is_some_and(|p| if done { p.quests.done.contains(&tid) } else { p.quests.active(tid).is_some() });
        info!("[archbot] {name} {} la quête « {qname} » depuis son journal", match (done, ok) { (true, true) => "rend", (true, false) => "ne peut pas rendre", (false, true) => "prend", (false, false) => "ne peut pas prendre" });
        return Ok(());
    }
    let Some(source) = giver_near(ctx, st, board, sid, tid, step == Step::Accept) else {
        info!("[archbot] {name} : aucun PNJ à portée pour la quête « {qname} »");
        return Ok(());
    };
    let (base, who, reach) = match source {
        Source::Npc(i) => {
            let npc = &ctx.npcs.npcs[i];
            let ev = npc.events.iter().find(|e| e.function == event_function::QUEST).expect("événement de quête");
            (build_mini(&mini::EVENT_BASE, &Fields::new(&mini::EVENT_BASE).with(0, 3).with(1, npc.cid).with(2, ev.event_id).with(3, event_function::QUEST)), npc.name.clone(), None)
        }
        Source::Object(id) => (
            build_mini(&mini::EVENT_BASE, &Fields::new(&mini::EVENT_BASE).with(0, crate::world::npcs::BASE_TYPE_OBJECT).with(1, id).with(3, event_function::QUEST)),
            format!("l'objet du monde {id}"),
            Some(crate::world::npc_events::range::QUEST as i64),
        ),
    };
    // Fenêtre des quêtes du PNJ ou de l'objet, comme le client avant de prendre ou de rendre.
    let es = &schema::EVENT_QUEST;
    let mut window = Fields::new(es).with(0, 0).with(1, base.clone()).with(2, cid);
    if let Some(r) = reach {
        window = window.with(3, r);
    }
    q::on_event(ctx, st, sid, &decode_packet(es, &build_packet(es, &window))?);
    match step {
        Step::Accept => {
            if st.players.get(&sid).is_some_and(|p| p.quests.active(tid).is_some()) {
                return Ok(());
            }
            q::on_packet(ctx, st, sid, &quest_packet(Fields::new(s).with(0, q::op::ACCEPT).with(1, cid).with(2, base).with(4, tid))?).await?;
            let ok = st.players.get(&sid).is_some_and(|p| p.quests.active(tid).is_some());
            info!("[archbot] {name} {} la quête « {qname} » chez {who}", if ok { "prend" } else { "ne peut pas prendre" });
        }
        Step::Complete => {
            let choice = if ctx.quests.get(tid).is_some_and(|t| !t.choices.is_empty()) { 0 } else { -1 };
            q::on_packet(ctx, st, sid, &quest_packet(Fields::new(s).with(0, q::op::COMPLETE).with(1, cid).with(2, base).with(4, tid).with(7, choice))?).await?;
            let ok = st.players.get(&sid).is_some_and(|p| p.quests.done.contains(&tid));
            info!("[archbot] {name} {} la quête « {qname} » chez {who}", if ok { "rend" } else { "ne peut pas rendre" });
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
    fn quetes_faisables() {
        let hunt = Some(Hunt { monster: 10, count: 5 });
        let base = QuestTemplate { tid: 1, hunts: [hunt, None], ..Default::default() };
        let never = |_: u32| false;
        assert!(doable(&base, never));
        // Objet à rapporter : laissé par le monstre, ramassé, remis au départ (au moins autant) ; pas trouvé ailleurs.
        let drop = QuestDrop { monster: 10, item: 500, rate: 50, count: 3 };
        assert!(doable(&QuestTemplate { item: Some((500, 3)), drops: vec![drop], ..base.clone() }, never));
        let gather = Gather { object: 1, item: 2, count: 1 };
        assert!(doable(&QuestTemplate { item: Some((2, 1)), gathers: [Some(gather), None, None, None, None], ..base.clone() }, never));
        assert!(doable(&QuestTemplate { hunts: [None, None], trans_item: Some((2995, 1)), item: Some((2995, 1)), ..base.clone() }, never));
        assert!(!doable(&QuestTemplate { trans_item: Some((2995, 1)), item: Some((2995, 2)), ..base.clone() }, never));
        assert!(!doable(&QuestTemplate { item: Some((600, 1)), ..base.clone() }, never));
        // Objet vendu en boutique : faisable.
        assert!(doable(&QuestTemplate { item: Some((600, 1)), ..base.clone() }, |i| i == 600));
        // Objets du monde où ramasser encore : rang 0 pas réuni, rang 2 réuni.
        let two = QuestTemplate { gathers: [Some(gather), None, Some(Gather { object: 7, item: 8, count: 2 }), None, None], ..base.clone() };
        assert_eq!(wanted_objects(&two, |i| if i == 8 { 2 } else { 0 }), vec![(0, 1)]);
        assert_eq!(wanted_objects(&two, |_| 0), vec![(0, 1), (2, 7)]);
        // Monstres encore demandés : compte de A incomplet, B rempli ; objet laissé pas encore réuni.
        let two = QuestTemplate { hunts: [hunt, Some(Hunt { monster: 11, count: 2 })], drops: vec![QuestDrop { monster: 12, item: 500, rate: 100, count: 1 }], ..base };
        let a = q::ActiveQuest { tid: 1, count_a: 3, count_b: 2, journal: false };
        assert_eq!(wanted_monsters(&two, &a, |_| 0), vec![10, 12]);
        assert_eq!(wanted_monsters(&two, &a, |_| 1), vec![10]);
    }
}
