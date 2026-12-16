//! Monde simulé pour les scénarios du moteur : un bot, des monstres, des objets au sol, un terrain à grille.
//!
//! Il reproduit les règles d'ArchCore utiles au moteur (marche du serveur vers la destination, approche
//! automatique en attaque, riposte et poursuite des monstres jusqu'à 5000 unités, régénération hors combat,
//! butin au tueur), de façon volontairement simple : il ne remplace pas le serveur, il vérifie que le
//! moteur prend des décisions cohérentes face à ces règles.

#![allow(dead_code)]

use archbot::world::*;
use archbot::{Action, BotConfig, Brain, BotState};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub struct GridTerrain {
    pub blocked: HashSet<(i64, i64)>,
    pub cell: f64,
}

impl GridTerrain {
    pub fn open() -> Self {
        GridTerrain { blocked: HashSet::new(), cell: 400.0 }
    }
    pub fn block_cell(&mut self, cx: i64, cz: i64) {
        self.blocked.insert((cx, cz));
    }
    pub fn wall_x(&mut self, cx: i64, z0: i64, z1: i64) {
        for z in z0..=z1 {
            self.blocked.insert((cx, z));
        }
    }
    pub fn wall_z(&mut self, cz: i64, x0: i64, x1: i64) {
        for x in x0..=x1 {
            self.blocked.insert((x, cz));
        }
    }
}

impl Terrain for GridTerrain {
    fn is_blocked(&self, x: f64, z: f64) -> bool {
        self.blocked.contains(&((x / self.cell).floor() as i64, (z / self.cell).floor() as i64))
    }
    fn cell_size(&self) -> f64 {
        self.cell
    }
}

#[derive(Clone, Debug)]
pub struct Mob {
    pub id: EntityId,
    pub pos: Pos,
    pub home: Pos,
    pub level: i32,
    pub hp: i32,
    pub hp_max: i32,
    pub alive: bool,
    pub aggro: Vec<EntityId>,
    pub hit_range: f64,
    pub damage: i32,
    pub next_hit: f64,
    pub respawn_at: Option<f64>,
    /// Instant de la mort : le cadavre reste visible 20 s, comme sur le serveur.
    pub died_at: Option<f64>,
    /// Distance à laquelle il attaque de lui-même (0 : seulement s'il est frappé).
    pub aggressive: f64,
}

impl Mob {
    pub fn new(id: EntityId, pos: Pos, level: i32, hp: i32, damage: i32) -> Self {
        Mob { id, pos, home: pos, level, hp, hp_max: hp, alive: true, aggro: Vec::new(), hit_range: 100.0, damage, next_hit: 0.0, respawn_at: None, died_at: None, aggressive: 0.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: EntityId,
    pub pos: Pos,
    pub owner: EntityId,
}

/// Le monde simulé.
pub struct Sim {
    pub me: SelfView,
    pub mobs: Vec<Mob>,
    pub items: Vec<Item>,
    pub terrain: GridTerrain,
    pub master: Option<PlayerView>,
    pub t: f64,
    start: Instant,
    pub my_damage: i32,
    last_hit: f64,
    last_combat: f64,
    regen_at: f64,
    next_item: EntityId,
    pub potions_drunk: u32,
    pub resurrections: u32,
    pub picked: u32,
    pub casts: u32,
    pub actions: HashMap<&'static str, u32>,
    pub states: HashSet<BotState>,
    pub respawn_secs: Option<f64>,
    /// Expérience donnée par monstre tué (64 bits ; 0 : aucune) ; montée de niveau quand `me.exp` atteint `me.exp_next`.
    pub exp_per_kill: u64,
    pub trace: Vec<String>,
    pub blocked_steps: u32,
    pub max_state_stay: HashMap<BotState, f64>,
    state_since: (BotState, f64),
    /// Terrains de chasse proposés au bot (comme l'hôte le ferait pour son niveau).
    pub hunting_grounds: Vec<Pos>,
    /// Rayon de perception des monstres (aucun : tous sont vus, comme dans les premiers scénarios).
    pub scan_radius: Option<f64>,
    /// Marchand proposé au bot ; `shops` : passages réussis (à 600 unités au plus, comme le serveur).
    pub merchant: Option<MerchantView>,
    /// Attaques arrêtées faute de munition.
    pub no_ammo_refusals: u32,
    pub shops: u32,
    /// Compétences apprises ; prêtes 3 s après un lancement. Effets posés (compétence, cible, fin) ; soins et
    /// renforcements reçus par le maître.
    pub skills: Vec<SkillView>,
    skill_ready_at: HashMap<u32, f64>,
    pub effects: Vec<(u32, EntityId, f64)>,
    pub master_heals: u32,
    pub master_buffs: u32,
    /// Lancements interrompus par un déplacement (comme sur le serveur).
    pub interrupted: u32,
    casting_until: Option<f64>,
    /// Réparateur proposé au bot ; `repairs` : réparations faites (à 650 unités au plus) ; usure de l'équipement par coup
    /// porté (part de durabilité ; 0 : pas d'usure), prix d'une réparation complète.
    pub repairer: Option<Pos>,
    pub repairs: u32,
    /// Marchand d'équipement proposé (une seule pièce à acheter) ; pièces achetées.
    pub gear_shop: Option<GearOffer>,
    pub gear_bought: u32,
    pub wear_per_hit: f64,
    pub full_repair_price: u64,
    /// Itinéraires par portail proposés ; trajets faits (à 1600 unités du départ, prix payé) ; portails en panne.
    pub portal_routes: Vec<PortalRoute>,
    pub portal_trips: u32,
    pub portals_broken: bool,
    /// Quête proposée (prise à 650 unités du PNJ), modèle de la quête remise à la prise, quêtes en cours, rendues
    /// (100 pièces chacune), abandonnées ; quêtes refusées à la prise.
    pub quest_offer: Option<QuestOffer>,
    pub quest_template: Option<SimQuest>,
    pub quests: Vec<SimQuest>,
    pub quests_done: u32,
    pub quests_abandoned: u32,
    pub quests_refused: bool,
    /// Ramassages sans effet (le serveur ne remet rien).
    pub gather_broken: bool,
    /// Récolte lancée (cadavre, quand), cadavres déjà récoltés.
    pub harvesting: Option<(EntityId, f64)>,
    pub harvested_corpses: HashSet<EntityId>,
    /// Parchemins de voyage : village où mène un retour, parchemins de retour et d'aller-retour portés, endroit où
    /// ramène l'aller-retour lu ; parchemins lus et retours faits.
    pub village: Option<Pos>,
    pub town_scrolls: u32,
    pub roundtrip_scrolls: u32,
    pub return_point: Option<Pos>,
    pub scroll_reads: u32,
    pub scroll_backs: u32,
}

impl Sim {
    pub fn new(me: SelfView) -> Self {
        Sim {
            me,
            mobs: Vec::new(),
            items: Vec::new(),
            terrain: GridTerrain::open(),
            master: None,
            t: 0.0,
            start: Instant::now(),
            my_damage: 20,
            last_hit: -10.0,
            last_combat: -100.0,
            regen_at: 10.0,
            next_item: 0x3000_0000,
            potions_drunk: 0,
            resurrections: 0,
            picked: 0,
            casts: 0,
            actions: HashMap::new(),
            states: HashSet::new(),
            respawn_secs: None,
            exp_per_kill: 0,
            trace: Vec::new(),
            blocked_steps: 0,
            max_state_stay: HashMap::new(),
            state_since: (BotState::Idle, 0.0),
            hunting_grounds: Vec::new(),
            scan_radius: None,
            merchant: None,
            shops: 0,
            skills: Vec::new(),
            skill_ready_at: HashMap::new(),
            effects: Vec::new(),
            master_heals: 0,
            master_buffs: 0,
            interrupted: 0,
            casting_until: None,
            repairer: None,
            repairs: 0,
            gear_shop: None,
            gear_bought: 0,
            wear_per_hit: 0.0,
            full_repair_price: 1000,
            portal_routes: Vec::new(),
            no_ammo_refusals: 0,
            portal_trips: 0,
            portals_broken: false,
            quest_offer: None,
            quest_template: None,
            quests: Vec::new(),
            quests_done: 0,
            quests_abandoned: 0,
            quests_refused: false,
            gather_broken: false,
            harvesting: None,
            harvested_corpses: HashSet::new(),
            village: None,
            town_scrolls: 0,
            roundtrip_scrolls: 0,
            return_point: None,
            scroll_reads: 0,
            scroll_backs: 0,
        }
    }

    pub fn now(&self) -> Instant {
        self.start + Duration::from_secs_f64(self.t)
    }

    pub fn perceive(&self) -> Perception<'_> {
        let in_combat = self.t - self.last_combat < 10.0;
        let mut me = self.me.clone();
        me.in_combat = in_combat;
        me.casting = self.casting_until.is_some_and(|c| self.t < c);
        me.effects = self.effects_of(me.id);
        let mut p = Perception::new(self.now(), me, &self.terrain);
        let master = self.master.as_ref().map(|m| m.id);
        for m in &self.mobs {
            if !m.alive && m.died_at.is_none_or(|d| self.t - d > 20.0) {
                continue;
            }
            if self.scan_radius.is_some_and(|r| m.pos.dist2d(self.me.pos) > r) {
                continue;
            }
            p.monsters.push(MonsterView {
                id: m.id,
                pos: m.pos,
                level: m.level,
                hp: m.hp,
                hp_max: m.hp_max,
                alive: m.alive,
                attackable: true,
                aggro_me: m.aggro.contains(&self.me.id),
                aggro_master: master.is_some_and(|id| m.aggro.contains(&id)),
                aggro_party: false,
                aggro_others: m.aggro.iter().any(|a| *a != self.me.id && Some(*a) != master),
                hit_range: m.hit_range,
                quest: false,
                aggressive: m.aggressive,
                pack: 1,
            });
        }
        archbot::combat::targeting::set_packs(&p.me, &mut p.monsters);
        for i in &self.items {
            p.items.push(GroundItemView { id: i.id, pos: i.pos, mine: i.owner == self.me.id, gold: false });
        }
        p.master = self.master.clone().map(|mut m| {
            m.effects = self.effects_of(m.id);
            m
        });
        p.skills = self.skills.iter().map(|s| SkillView { ready: self.skill_ready_at.get(&s.id).is_none_or(|r| self.t >= *r), ..s.clone() }).collect();
        p.hunting_grounds = self.hunting_grounds.clone();
        p.merchant = self.merchant;
        p.repairer = self.repairer;
        p.gear = self.gear_shop.filter(|_| self.gear_bought == 0);
        p.portal_routes = self.portal_routes.clone();
        p.quests = self
            .quests
            .iter()
            .map(|q| {
                let rest = q.kills >= q.need && q.gathered >= q.gather_need && q.harvested >= q.harvest_need && q.crafted >= q.craft_need;
                // Objet fabriqué : l'achat porte sur un matériau, proposé dès le début et requis pour fabriquer.
                let crafting = q.craft_need > 0;
                QuestView {
                    id: q.id,
                    done: rest && (crafting || q.bought >= q.buy_need),
                    turn_in: Some(q.turn_in),
                    area: (q.kills < q.need || q.harvested < q.harvest_need).then_some(q.area),
                    gather: (q.gathered < q.gather_need).then_some(q.gather_at),
                    purchase: ((rest || crafting && q.crafted < q.craft_need) && q.bought < q.buy_need).then_some(QuestPurchase { at: q.buy_at, cost: q.buy_cost }),
                    harvest_prep: ((q.harvested < q.harvest_need || q.crafted < q.craft_need) && !q.prepared).then_some(QuestPurchase { at: q.prep_at, cost: q.prep_cost }),
                    craft: q.prepared && q.harvested >= q.harvest_need && q.bought >= q.buy_need && q.crafted < q.craft_need,
                    progress: q.trained as u64 * 10,
                }
            })
            .collect();
        p.quest_offer = self.quest_offer;
        for m in p.monsters.iter_mut() {
            m.quest = self.quests.iter().any(|q| (q.kills < q.need && q.mobs.contains(&m.id)) || (q.harvested < q.harvest_need && q.harvest_mobs.contains(&m.id)));
        }
        // Cadavre à récolter (comme l'hôte : préparé, objet encore à réunir, cadavre de moins de 20 s pas encore récolté).
        let wanted: Vec<EntityId> = self.quests.iter().filter(|q| q.prepared && q.harvested < q.harvest_need).flat_map(|q| q.harvest_mobs.clone()).collect();
        p.corpse = self
            .mobs
            .iter()
            .filter(|m| !m.alive && wanted.contains(&m.id) && m.died_at.is_some_and(|d| self.t - d <= 20.0) && !self.harvested_corpses.contains(&m.id))
            .min_by(|a, b| a.pos.dist2d(self.me.pos).total_cmp(&b.pos.dist2d(self.me.pos)))
            .map(|m| CorpseView { id: m.id, pos: m.pos });
        let held = self.town_scrolls + self.roundtrip_scrolls;
        p.scrolls = ScrollView { village: self.village.filter(|_| held > 0), town: self.town_scrolls, roundtrip: self.roundtrip_scrolls, return_point: self.return_point };
        p
    }

    fn effects_of(&self, id: EntityId) -> Vec<ActiveEffect> {
        self.effects.iter().filter(|e| e.1 == id && self.t < e.2).map(|e| ActiveEffect { tid: e.0, family: 0 }).collect()
    }

    /// Un déplacement pendant une incantation l'interrompt.
    fn interrupt(&mut self) {
        if self.casting_until.take().is_some_and(|c| self.t < c) {
            self.interrupted += 1;
        }
    }

    /// Lancement d'une compétence amie : PM, portée d'un ami, soin de 40 % ou effet posé (et sur le maître dans la zone
    /// d'une compétence de groupe).
    fn cast_support(&mut self, skill: u32, target: EntityId) {
        let Some(s) = self.skills.iter().find(|s| s.id == skill).cloned() else { return };
        if self.skill_ready_at.get(&skill).is_some_and(|r| self.t < *r) || self.me.mp < s.cost_mp {
            return;
        }
        let range = if s.range > 0.0 { s.range } else { self.me.attack_range.max(50.0) };
        let master = self.master.as_ref().map(|m| (m.id, m.pos));
        let mut targets = Vec::new();
        if target == self.me.id {
            targets.push(target);
            if let Some((id, pos)) = master.filter(|(_, pos)| s.party && pos.dist2d(self.me.pos) <= s.area) {
                let _ = pos;
                targets.push(id);
            }
        } else if master.is_some_and(|(id, pos)| id == target && s.on_friend && pos.dist2d(self.me.pos) <= range + 50.0) {
            targets.push(target);
        } else {
            return;
        }
        self.me.mp -= s.cost_mp;
        self.skill_ready_at.insert(skill, self.t + 3.0);
        self.casting_until = Some(self.t + s.cast_ms as f64 / 1000.0);
        for t in targets {
            if s.heals {
                if t == self.me.id {
                    self.me.hp = (self.me.hp + self.me.hp_max * 2 / 5).min(self.me.hp_max);
                } else if let Some(m) = self.master.as_mut() {
                    m.hp = (m.hp + m.hp_max * 2 / 5).min(m.hp_max);
                    self.master_heals += 1;
                }
            }
            if s.buff {
                self.effects.retain(|e| !(e.0 == s.tid && e.1 == t));
                self.effects.push((s.tid, t, self.t + s.duration_ms as f64 / 1000.0));
                if t != self.me.id {
                    self.master_buffs += 1;
                }
            }
        }
    }

    pub fn apply(&mut self, actions: &[Action]) {
        for a in actions {
            *self.actions.entry(a.kind()).or_default() += 1;
            match a {
                Action::MoveTo(d) => {
                    if !self.me.dead {
                        self.interrupt();
                        self.me.dest = Some(*d);
                    }
                }
                Action::Stop => {
                    self.interrupt();
                    self.me.dest = None;
                }
                Action::Attack(id) => {
                    if self.mobs.iter().any(|m| m.id == *id && m.alive) {
                        self.me.attacking = Some(*id);
                    }
                }
                Action::StopAttack => self.me.attacking = None,
                Action::PickUp(id) => {
                    if let Some(i) = self.items.iter().position(|i| i.id == *id) {
                        let item = &self.items[i];
                        if item.owner == self.me.id && self.me.pos.dist2d(item.pos) <= 2000.0 {
                            self.items.remove(i);
                            self.picked += 1;
                        }
                    }
                }
                Action::Resurrect => {
                    if self.me.dead {
                        self.me.dead = false;
                        self.me.hp = self.me.hp_max;
                        self.me.pos = self.me.home;
                        self.me.dest = None;
                        self.me.invincible = true;
                        self.resurrections += 1;
                    }
                }
                Action::Potion(PotionKind::Hp) => {
                    if self.me.hp_potions > 0 {
                        self.me.hp_potions -= 1;
                        self.me.hp = (self.me.hp + 75).min(self.me.hp_max);
                        self.potions_drunk += 1;
                    }
                }
                Action::Potion(PotionKind::Mp) => {
                    if self.me.mp_potions > 0 {
                        self.me.mp_potions -= 1;
                        self.me.mp = (self.me.mp + 45).min(self.me.mp_max);
                        self.potions_drunk += 1;
                    }
                }
                Action::Cast { skill, target } => {
                    self.casts += 1;
                    self.cast_support(*skill, *target);
                }
                Action::AcceptQuest(id) => {
                    if let (Some(o), Some(t)) = (self.quest_offer, self.quest_template.clone()) {
                        // Comme le serveur : refus d'une quête déjà en cours. L'offre reste jusqu'à la remise, comme celle
                        // de l'hôte, refaite plus tard.
                        if o.id == *id && o.giver.dist2d(self.me.pos) <= 650.0 && !self.quests_refused && !self.quests.iter().any(|q| q.id == *id) {
                            self.quests.push(t);
                        }
                    }
                }
                Action::CompleteQuest(id) => {
                    if let Some(i) = self.quests.iter().position(|q| q.id == *id && q.kills >= q.need && q.gathered >= q.gather_need && q.harvested >= q.harvest_need && q.crafted >= q.craft_need && (q.craft_need > 0 || q.bought >= q.buy_need) && q.turn_in.dist2d(self.me.pos) <= 650.0) {
                        self.quests.remove(i);
                        self.quests_done += 1;
                        self.quest_offer = None;
                        self.me.money += 100;
                    }
                }
                Action::GatherQuest(id) => {
                    // Comme le serveur : un exemplaire à 1600 unités au plus de l'objet du monde, s'il en manque.
                    if let Some(q) = self.quests.iter_mut().filter(|_| !self.gather_broken).find(|q| q.id == *id && q.gathered < q.gather_need && q.gather_at.dist2d(self.me.pos) <= 1600.0) {
                        q.gathered += 1;
                    }
                }
                Action::PrepareHarvest(id) => {
                    // Comme le serveur : compétence et outil obtenus d'un coup, chez le PNJ (650 unités), payés.
                    let (pos, money) = (self.me.pos, self.me.money);
                    if let Some(q) = self.quests.iter_mut().find(|q| q.id == *id && !q.prepared && q.prep_at.dist2d(pos) <= 650.0 && money >= q.prep_cost) {
                        q.prepared = true;
                        self.me.money -= q.prep_cost;
                    }
                }
                Action::CraftForQuest(id) => {
                    // Comme le serveur : préparé, matériaux réunis (les récoltes), une fabrication réussie.
                    if let Some(q) = self.quests.iter_mut().find(|q| q.id == *id && q.prepared && q.harvested >= q.harvest_need && q.bought >= q.buy_need && q.crafted < q.craft_need) {
                        if q.trained < q.train_need {
                            // Entraînement : les matériaux récoltés sont consommés, l'expérience avance.
                            q.trained += 1;
                            q.harvested = 0;
                        } else {
                            q.crafted += 1;
                        }
                    }
                }
                Action::HarvestBegin(c) => {
                    // Comme le serveur : cadavre à 300 unités au plus, pas encore récolté.
                    if self.mobs.iter().any(|m| m.id == *c && !m.alive && m.pos.dist2d(self.me.pos) <= 300.0) && !self.harvested_corpses.contains(c) {
                        self.harvesting = Some((*c, self.t));
                    }
                }
                Action::HarvestEnd(c) => {
                    // La barre de 5,4 s écoulée sur place : un objet de plus pour la première quête qui en manque.
                    if self.harvesting.take().is_some_and(|(h, t0)| h == *c && self.t - t0 >= 5.4) {
                        self.harvested_corpses.insert(*c);
                        if let Some(q) = self.quests.iter_mut().find(|q| q.prepared && q.harvested < q.harvest_need && q.harvest_mobs.contains(c)) {
                            q.harvested += 1;
                        }
                    }
                }
                Action::BuyForQuest(id) => {
                    // Comme le serveur : chez le marchand (650 unités), payé, d'un coup.
                    let (pos, money) = (self.me.pos, self.me.money);
                    if let Some(q) = self.quests.iter_mut().find(|q| q.id == *id && q.bought < q.buy_need && q.buy_at.dist2d(pos) <= 650.0 && money >= q.buy_cost) {
                        q.bought = q.buy_need;
                        self.me.money -= q.buy_cost;
                    }
                }
                Action::AbandonQuest(id) => {
                    if let Some(i) = self.quests.iter().position(|q| q.id == *id) {
                        self.quests.remove(i);
                        self.quests_abandoned += 1;
                    }
                }
                Action::UsePortal { route } => {
                    // Un trajet de n'importe quel itinéraire proposé (premier ou suivant).
                    if let Some(r) = self.portal_routes.iter().flat_map(|r| r.hops()).find(|h| h.id == *route) {
                        if !self.portals_broken && r.depart.dist2d(self.me.pos) <= 1600.0 && self.me.money >= r.fee && self.t - self.last_combat >= 10.0 {
                            self.me.money -= r.fee;
                            self.me.pos = r.landing;
                            self.me.dest = None;
                            self.portal_trips += 1;
                        }
                    }
                }
                Action::TownScroll { roundtrip } => {
                    // Comme le serveur : hors combat, un parchemin consommé ; l'aller-retour garde l'endroit quitté.
                    let held = if *roundtrip { &mut self.roundtrip_scrolls } else { &mut self.town_scrolls };
                    if let (Some(v), true, true) = (self.village, *held > 0, self.t - self.last_combat >= 10.0) {
                        *held -= 1;
                        if *roundtrip {
                            self.return_point = Some(self.me.pos);
                        }
                        self.me.pos = v;
                        self.me.dest = None;
                        self.scroll_reads += 1;
                    }
                }
                Action::ScrollBack => {
                    if let (Some(b), true) = (self.return_point, self.t - self.last_combat >= 10.0) {
                        self.return_point = None;
                        self.me.pos = b;
                        self.me.dest = None;
                        self.scroll_backs += 1;
                    }
                }
                Action::BuyGear => {
                    // Comme le serveur : chez le marchand (650 unités), payé ; la pièce achetée est portée ensuite.
                    if let Some(g) = self.gear_shop.filter(|g| g.at.dist2d(self.me.pos) <= 650.0 && self.me.money >= g.cost && self.gear_bought == 0) {
                        self.me.money -= g.cost;
                        self.gear_bought += 1;
                    }
                }
                Action::Repair => {
                    if self.repairer.is_some_and(|r| r.dist2d(self.me.pos) <= 650.0) && self.me.money >= self.me.repair_cost {
                        self.me.money -= self.me.repair_cost;
                        self.me.repair_cost = 0;
                        self.me.gear_condition = 1.0;
                        self.repairs += 1;
                    }
                }
                Action::Shop { hp_potions, ammo, .. } => {
                    if let Some(m) = self.merchant.filter(|m| m.pos.dist2d(self.me.pos) <= 650.0) {
                        // Vente : 10 pièces par objet ; achat : autant de potions que demandé et payable.
                        self.me.money += 10 * self.me.junk_items as u64;
                        self.me.free_slots += self.me.junk_items;
                        self.me.junk_items = 0;
                        let n = (*hp_potions as u64).min(self.me.money / m.potion_price.max(1)) as u32;
                        self.me.money -= n as u64 * m.potion_price;
                        self.me.hp_potions += n;
                        if let (Some(have), Some(price)) = (self.me.ammo, m.ammo_price) {
                            let k = if price == 0 { *ammo as u64 } else { (*ammo as u64).min(self.me.money / price) };
                            self.me.money -= k * price;
                            self.me.ammo = Some(have + k as u32);
                        }
                        self.shops += 1;
                    }
                }
                _ => {}
            }
        }
    }

    /// Avance le monde de `dt` secondes.
    pub fn step(&mut self, dt: f64) {
        let me_id = self.me.id;
        if self.me.invincible && self.t - self.last_combat > 10.0 {
            self.me.invincible = false;
        }
        // Marche du serveur.
        if let Some(d) = self.me.dest {
            if self.me.dead {
                self.me.dest = None;
            } else {
                let next = self.me.pos.step_toward(d, self.me.run_speed * dt);
                if self.terrain.is_blocked(next.x as f64, next.z as f64) {
                    self.blocked_steps += 1;
                }
                self.me.pos = next;
                if self.me.pos.dist2d(d) < 1.0 {
                    self.me.dest = None;
                }
            }
        }
        // Attaque du bot : approche automatique, coups toutes les secondes.
        if let Some(target) = self.me.attacking {
            match self.mobs.iter_mut().find(|m| m.id == target && m.alive) {
                None => self.me.attacking = None,
                Some(m) => {
                    let reach = self.me.attack_range.max(50.0) + m.hit_range + 50.0;
                    let dist = self.me.pos.dist2d(m.pos);
                    if dist > reach {
                        if self.me.dest.is_none() {
                            self.me.dest = Some(self.me.pos.at_distance_from(m.pos, m.hit_range / 2.0));
                        }
                    } else if self.me.ammo == Some(0) {
                        // Plus de munition : le coup ne part pas, l'attaque est arrêtée (comme le serveur).
                        self.me.attacking = None;
                        self.no_ammo_refusals += 1;
                    } else if self.t - self.last_hit >= 1.0 {
                        self.me.dest = None;
                        if let Some(n) = self.me.ammo.as_mut() {
                            *n -= 1;
                        }
                        self.last_hit = self.t;
                        self.last_combat = self.t;
                        m.hp -= self.my_damage;
                        if self.wear_per_hit > 0.0 {
                            self.me.gear_condition = (self.me.gear_condition - self.wear_per_hit).max(0.0);
                            self.me.repair_cost = ((1.0 - self.me.gear_condition) * self.full_repair_price as f64) as u64;
                        }
                        if !m.aggro.contains(&me_id) {
                            m.aggro.push(me_id);
                        }
                        if m.hp <= 0 {
                            for q in self.quests.iter_mut().filter(|q| q.mobs.contains(&m.id) && q.kills < q.need) {
                                q.kills += 1;
                            }
                            m.hp = 0;
                            m.alive = false;
                            m.aggro.clear();
                            m.respawn_at = self.respawn_secs.map(|s| self.t + s);
                            m.died_at = Some(self.t);
                            self.me.attacking = None;
                            let id = self.next_item;
                            self.next_item += 1;
                            self.items.push(Item { id, pos: m.pos, owner: me_id });
                            if self.exp_per_kill > 0 {
                                self.me.exp += self.exp_per_kill;
                                self.me.exp_total += self.exp_per_kill;
                                while self.me.exp_next > 0 && self.me.exp >= self.me.exp_next {
                                    self.me.exp -= self.me.exp_next;
                                    self.me.level += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Monstres : poursuite et coups ; réapparition.
        let me_pos = self.me.pos;
        let mut damage_taken = 0;
        for m in &mut self.mobs {
            if !m.alive {
                if m.respawn_at.is_some_and(|r| self.t >= r) {
                    // Un monstre réapparu est un nouveau cadavre à venir (le même identifiant ici).
                    self.harvested_corpses.remove(&m.id);
                    m.alive = true;
                    m.hp = m.hp_max;
                    m.pos = m.home;
                    m.respawn_at = None;
                    m.died_at = None;
                }
                continue;
            }
            if !m.aggro.contains(&me_id) {
                // Comme le serveur : un monstre agressif engage qui passe à sa portée, sauf un mort ou un invincible.
                if m.aggressive > 0.0 && !self.me.dead && !self.me.invincible && m.pos.dist2d(me_pos) <= m.aggressive {
                    m.aggro.push(me_id);
                } else {
                    continue;
                }
            }
            let dist = m.pos.dist2d(me_pos);
            if dist > 5000.0 || self.me.dead || self.me.invincible {
                m.aggro.retain(|a| *a != me_id);
                continue;
            }
            if dist > m.hit_range + 50.0 {
                m.pos = m.pos.step_toward(me_pos, if m.aggressive > 0.0 { 600.0 } else { 350.0 } * dt);
            } else if self.t >= m.next_hit {
                m.next_hit = self.t + 1.5;
                damage_taken += m.damage;
            }
        }
        if damage_taken > 0 && !self.me.dead {
            self.last_combat = self.t;
            self.me.hp -= damage_taken;
            if self.me.hp <= 0 {
                self.me.hp = 0;
                self.me.dead = true;
                self.me.attacking = None;
                self.me.dest = None;
                for m in &mut self.mobs {
                    m.aggro.clear();
                }
            }
        }
        // Régénération hors combat (1,5 % + 5 toutes les 10 s).
        if !self.me.dead && self.t - self.last_combat >= 10.0 && self.t >= self.regen_at {
            self.regen_at = self.t + 10.0;
            self.me.hp = (self.me.hp + (self.me.hp_max as f64 * 0.015) as i32 + 5).min(self.me.hp_max);
            self.me.mp = (self.me.mp + (self.me.mp_max as f64 * 0.015) as i32 + 5).min(self.me.mp_max);
        }
        self.t += dt;
    }

    /// Fait vivre le bot `seconds` secondes par pas de `dt`.
    pub fn run(&mut self, brain: &mut Brain, cfg: &BotConfig, seconds: f64, dt: f64) {
        let mut elapsed = 0.0;
        while elapsed < seconds {
            let actions = {
                let p = self.perceive();
                brain.think(&p, cfg)
            };
            self.apply(&actions);
            self.states.insert(brain.state);
            if brain.state != self.state_since.0 {
                let stay = self.t - self.state_since.1;
                let e = self.max_state_stay.entry(self.state_since.0).or_default();
                *e = e.max(stay);
                self.trace.push(format!("t={:.1} {} → {} ({})", self.t, self.state_since.0, brain.state, brain.reason));
                self.state_since = (brain.state, self.t);
            }
            self.step(dt);
            elapsed += dt;
        }
        let stay = self.t - self.state_since.1;
        let e = self.max_state_stay.entry(self.state_since.0).or_default();
        *e = e.max(stay);
    }
}

pub fn warrior(id: u32, pos: Pos) -> SelfView {
    SelfView { id, name: format!("Bot{id}"), pos, home: pos, hp: 120, hp_max: 120, mp: 32, mp_max: 32, level: 3, class: ClassKind::Melee, attack_range: 80.0, run_speed: 1200.0, ..Default::default() }
}

/// Quête du monde simulé : tuer `need` monstres parmi `mobs` (vers `area`), ramasser `gather_need` objets sur l'objet du
/// monde en `gather_at`, rendue au PNJ en `turn_in`.
#[derive(Clone, Debug, Default)]
pub struct SimQuest {
    pub id: u32,
    pub need: u32,
    pub kills: u32,
    pub gather_need: u32,
    pub gathered: u32,
    pub gather_at: Pos,
    /// Objet à acheter `buy_need` fois chez le marchand en `buy_at`, pour `buy_cost` en tout.
    pub buy_need: u32,
    pub bought: u32,
    pub buy_at: Pos,
    pub buy_cost: u64,
    /// Objet à récolter `harvest_need` fois sur les cadavres de `harvest_mobs`, après la préparation (compétence et
    /// outil) en `prep_at`, pour `prep_cost`.
    pub harvest_need: u32,
    pub harvested: u32,
    pub harvest_mobs: Vec<EntityId>,
    pub prep_at: Pos,
    pub prep_cost: u64,
    pub prepared: bool,
    /// Objet à fabriquer `craft_need` fois (une fabrication réussie chacune), les récoltes faites et la préparation
    /// faite.
    pub craft_need: u32,
    pub crafted: u32,
    /// Fabrications d'entraînement à faire d'abord (compétence trop basse pour la recette) : chacune consomme les
    /// récoltes et fait avancer l'expérience (10 par fabrication), sans compter pour la quête.
    pub train_need: u32,
    pub trained: u32,
    pub mobs: Vec<EntityId>,
    pub turn_in: Pos,
    pub area: Pos,
}
