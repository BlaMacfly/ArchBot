//! Gestionnaire des bots : population autonome, boucle d'IA à cadence réglée, répartition des bots entre les
//! tours, invitations de groupe, rotation des sessions, métriques.
//!
//! La boucle tourne dans une tâche tokio à part (comme la boucle de combat d'ArchCore) et prend le verrou du
//! monde à chaque tour ; elle ne traite que `ArchBot.BotsPerTick` bots par tour, les autres attendant le tour
//! suivant, et un bot sans vrai joueur à `ArchBot.FarFromPlayersUnits` ne pense qu'un tour sur
//! `ArchBot.FarTickDivisor`. Une entrée en jeu au plus par `ArchBot.SpawnIntervalMs`.

use super::persistence::{self, BotRow};
use super::{actions, grounds, lifecycle, merchant, perception, portals, quests, repairs, Shared};
use crate::world::{World, WorldState};
use crate::{info, warn};
use archbot::population::SpawnPacer;
use archbot::world::Pos;
use archbot::{BotConfig, Brain, Metrics};
use archcore_net::Vec3;
use rand::rngs::StdRng;
use rand::SeedableRng;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Sous cette part de PV, un bot en combat pense à chaque tour, même loin des vrais joueurs.
const DANGER_BELOW: f64 = 0.8;
/// Explorations de suite sans proie au bout desquelles un bot cherche un terrain plus loin, même si des proches existent.
const LOST_AFTER: u32 = 10;
/// Terrains de chasse cherchés à nouveau au bout de ce temps, ou plus tôt si des distances étaient encore en calcul.
const SEARCH_EVERY: Duration = Duration::from_secs(60);
const SEARCH_RETRY: Duration = Duration::from_secs(2);
/// Entre deux remises à zéro automatiques.
const RESET_EVERY: Duration = Duration::from_secs(60);
/// Attente au plus avant de faire sortir un bot en combat ou mort quand la population visée baisse.
const SURPLUS_PATIENCE: Duration = Duration::from_secs(30);

/// Un bot en jeu.
pub struct BotEntry {
    pub cid: u32,
    pub name: String,
    pub brain: Brain,
    /// Point d'ancrage (exploration, refuge).
    pub home: Pos,
    pub entered_at: Instant,
    /// Fin de session (rotation), s'il y en a une.
    pub session_end: Option<Instant>,
    /// Compteurs déjà reportés dans les métriques : victoires, morts, niveaux, expérience (64 bits).
    pub counted: (u32, u32, u32, u64),
    pub row: BotRow,
    /// Terrains de chasse proposés au moteur, calculés pour (niveau, instant) ; refaits à chaque niveau et chaque minute.
    pub grounds: Vec<Pos>,
    pub grounds_for: Option<(i32, Instant)>,
    /// Marchand et réparateur proposés au moteur (refaits avec les terrains de chasse).
    pub merchant: Option<archbot::world::MerchantView>,
    pub repairer: Option<archbot::world::Pos>,
    /// Marchand d'équipement proposé au moteur (refait avec les terrains de chasse).
    pub gear: Option<archbot::world::GearOffer>,
    /// Itinéraires par portail vers un terrain de son niveau (refaits avec les terrains de chasse).
    pub portal_routes: Vec<archbot::world::PortalRoute>,
    /// Aucun terrain de son niveau à `MaxTravelUnits` à pied.
    pub lost: bool,
    /// Passage en cours chez un marchand : il reste sur place le temps de vendre.
    pub visit: Option<merchant::Visit>,
    /// Quête de chasse proposée au moteur (refaite avec les terrains de chasse).
    pub quest_offer: Option<archbot::world::QuestOffer>,
    /// Quêtes en cours et finies lors de cette proposition : une suite est proposée dès qu'elles changent, sans attendre la
    /// recherche suivante (le bot quitterait son village entre deux quêtes).
    pub quests_at: (usize, usize),
    /// Quêtes prises, rendues et abandonnées déjà comptées.
    pub quests_seen: (u32, u32, u32),
    /// Départs vers un terrain de chasse déjà annoncés au journal, passages chez le marchand déjà comptés.
    pub relocations_seen: u32,
    pub ways_out_seen: u32,
    pub grounds_left_seen: u32,
    pub shops_seen: u32,
    pub repairs_seen: u32,
    pub portal_trips_seen: u32,
    /// Soins d'allié et renforcements déjà comptés.
    pub heals_seen: u32,
    pub purges_seen: u32,
    pub buffs_seen: u32,
}

pub struct Manager {
    pub cfg: BotConfig,
    /// Bots en jeu, par identifiant de session.
    pub bots: HashMap<u32, BotEntry>,
    /// Population de bots autonomes visée.
    pub target_population: usize,
    /// Population de référence (`ArchBot.InitialPopulation`, puis `/bot population n`) : avec
    /// `ArchBot.PopulationByHour`, la population visée en est la part prévue pour l'heure.
    pub base_population: usize,
    /// Personnages de bots en base, pas en jeu.
    pub pool: Vec<BotRow>,
    pacer: SpawnPacer,
    /// Depuis quand la population dépasse la cible sans bot au calme à faire sortir (patience de 30 s).
    surplus_since: Option<Instant>,
    /// Prochaine remise à zéro permise (`RESET_EVERY`).
    next_reset: Option<Instant>,
    rng: StdRng,
    pub metrics: Metrics,
    /// Groupes de bots formés par l'hôte.
    pub bot_parties: super::bot_parties::BotParties,
    tick: u64,
    /// Terrains de chasse du monde, calculés au premier tour (les monstres sont alors chargés).
    grounds: Option<std::sync::Arc<grounds::Grounds>>,
    threats: Option<std::sync::Arc<grounds::Threats>>,
    /// Distances à pied déjà calculées (recherche élargie).
    walks: grounds::Walks,
    /// Marchands qui vendent des potions, recensés au premier tour.
    merchants: Option<merchant::Merchants>,
    /// Réparateurs, recensés au premier tour.
    repairers: Option<repairs::Repairers>,
    /// Marchands d'équipement, recensés au premier tour.
    gear_shops: Option<super::gear::GearShops>,
    /// Trajets en portail utilisables par les bots, recensés au premier tour.
    portals: Option<portals::PortalNet>,
    /// Quêtes de chasse et PNJ de quête, recensés au premier tour.
    quests: Option<quests::QuestBoard>,
    /// Pont vers l'API Claude (`ArchBot.Claude.Enable`), si un identifiant d'accès est trouvé.
    pub claude: Option<super::claude::Bridge>,
}

impl Manager {
    pub fn new(cfg: BotConfig, pool: Vec<BotRow>) -> Self {
        let target = if cfg.autonomous { cfg.initial_population.min(cfg.max_bots) } else { 0 };
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(1);
        let claude = super::claude::Bridge::new(&cfg);
        Manager {
            pacer: SpawnPacer::new(Duration::from_millis(cfg.spawn_interval_ms)),
            surplus_since: None,
            next_reset: None,
            cfg,
            bots: HashMap::new(),
            target_population: target,
            base_population: target,
            pool,
            rng: StdRng::seed_from_u64(seed),
            metrics: Metrics::default(),
            tick: 0,
            grounds: None,
            threats: None,
            walks: Default::default(),
            merchants: None,
            repairers: None,
            gear_shops: None,
            bot_parties: Default::default(),
            portals: None,
            quests: None,
            claude,
        }
    }

    /// Pourcentage de l'horaire de population à l'heure locale du serveur, avec l'heure et la minute ;
    /// `None` sans horaire.
    pub fn schedule_now(&self) -> Option<(f64, u32, u32)> {
        use chrono::Timelike;
        let s = self.cfg.population_by_hour.as_ref()?;
        let t = chrono::Local::now();
        Some((archbot::population::schedule_percent(s, t.hour(), t.minute()), t.hour(), t.minute()))
    }

    /// Population visée pour la référence `base` à cette heure (la référence elle-même sans horaire).
    pub fn scheduled(&self, base: usize) -> usize {
        match self.schedule_now() {
            Some((pct, ..)) => archbot::population::scheduled_target(base, pct),
            None => base,
        }
        .min(self.cfg.max_bots)
    }

    /// Change à la main la population visée (`/bot spawn`, `/bot despawn`) : avec un horaire, la référence est
    /// recalculée pour que la cible tienne à cette heure, puis suive l'horaire.
    pub fn retarget(&mut self, target: usize) {
        self.target_population = target;
        self.base_population = match self.schedule_now() {
            Some((pct, ..)) => archbot::population::base_for(target, pct).unwrap_or(self.base_population),
            None => target,
        };
    }

    pub fn is_bot(&self, sid: u32) -> bool {
        self.bots.contains_key(&sid)
    }

    pub fn sid_of(&self, cid: u32) -> Option<u32> {
        self.bots.iter().find(|(_, e)| e.cid == cid).map(|(s, _)| *s)
    }

    /// Sessions des compagnons du maître `master` (CID), dans un ordre stable.
    pub fn companions_of(&self, master: u32) -> Vec<u32> {
        let mut v: Vec<u32> = self.bots.iter().filter(|(_, e)| e.brain.companion().is_some_and(|c| c.master == master)).map(|(s, _)| *s).collect();
        v.sort_unstable();
        v
    }

    /// Le bot `sid` est le compagnon d'un joueur (et non d'un chef de groupe de bots).
    pub fn hired(&self, sid: u32) -> bool {
        self.bots.get(&sid).is_some_and(|e| e.brain.is_companion()) && !self.bot_parties.follows(sid)
    }

    /// Un joueur (pas un bot) est dans le groupe du bot `sid`.
    pub fn with_human(&self, st: &WorldState, sid: u32) -> bool {
        let Some(e) = self.bots.get(&sid) else { return false };
        st.parties.party_of(e.cid).is_some_and(|g| g.members.iter().any(|c| self.sid_of(*c).is_none()))
    }

    /// Bots autonomes, membres des groupes de bots compris (ils comptent dans la population visée).
    pub fn autonomous_count(&self) -> usize {
        self.bots.keys().filter(|s| !self.hired(**s)).count()
    }

    /// Fait entrer un bot : un personnage de la réserve, sinon un personnage créé. Rend sa session.
    pub async fn spawn_one(&mut self, world: &World, st: &mut WorldState) -> anyhow::Result<Option<u32>> {
        if self.bots.len() >= self.cfg.max_bots {
            return Ok(None);
        }
        // Personnages de la réserve déjà au niveau de remise à zéro : écartés pour de bon.
        while let Some(r) = self.pool.pop_if(|r| archbot::population::due_for_reset(r.level, self.cfg.reset_level)) {
            self.erase(world, &r).await;
        }
        let row = match self.pool.pop() {
            Some(r) => r,
            None => match lifecycle::create_bot(&world.ctx, &self.cfg, &mut self.rng).await? {
                Some(r) => r,
                None => return Ok(None),
            },
        };
        let Some(sid) = lifecycle::enter(world, st, &row).await? else {
            warn!("[archbot] {} n'a pas pu entrer en jeu", row.name);
            return Ok(None);
        };
        let now = Instant::now();
        let home = if row.home == Vec3::default() { st.players.get(&sid).map(|p| perception::to_pos(p.ch.pos())).unwrap_or_default() } else { perception::to_pos(row.home) };
        let session_end = archbot::population::session_length(&mut self.rng, self.cfg.rotation_minutes).map(|d| now + d);
        let (cid, name) = (row.character_id, row.name.clone());
        self.bots.insert(sid, BotEntry { cid, name: name.clone(), brain: Brain::new(cid as u64), home, entered_at: now, session_end, counted: (0, 0, 0, 0), row, grounds: Vec::new(), grounds_for: None, merchant: None, repairer: None, gear: None, portal_routes: Vec::new(), lost: false, visit: None, quest_offer: None, quests_at: (0, 0), quests_seen: (0, 0, 0), relocations_seen: 0, ways_out_seen: 0, grounds_left_seen: 0, shops_seen: 0, repairs_seen: 0, portal_trips_seen: 0, heals_seen: 0, purges_seen: 0, buffs_seen: 0 });
        self.metrics.spawned += 1;
        info!("[archbot] {name} entre en jeu (session #{sid}, {} bot(s))", self.bots.len());
        Ok(Some(sid))
    }

    /// Fait entrer un bot et le place près de `at` (compagnon engagé loin de tout bot libre).
    pub async fn spawn_near(&mut self, world: &World, st: &mut WorldState, at: Vec3) -> anyhow::Result<Option<u32>> {
        let Some(sid) = self.spawn_one(world, st).await? else { return Ok(None) };
        let x = at.x as f64 + 150.0;
        let z = at.z as f64 + 150.0;
        crate::world::teleport(&world.ctx, st, sid, x, None, z).await?;
        if let Some(e) = self.bots.get_mut(&sid) {
            e.home = perception::to_pos(at);
        }
        Ok(Some(sid))
    }

    /// Sort un bot du monde ; son personnage retourne dans la réserve (ou est marqué supprimé sans persistance).
    pub async fn despawn(&mut self, world: &World, st: &mut WorldState, sid: u32) {
        self.take_out(world, st, sid, false).await;
    }

    /// Remet un bot à zéro : il quitte le monde, son personnage est marqué supprimé. La population visée ne change pas :
    /// un autre personnage de la réserve, sinon un nouveau, prend sa place.
    pub async fn reset(&mut self, world: &World, st: &mut WorldState, sid: u32) {
        self.take_out(world, st, sid, true).await;
    }

    /// Remet à zéro tous les bots autonomes, en jeu et en réserve (pas les compagnons engagés). Rend leur nombre.
    pub async fn reset_all(&mut self, world: &World, st: &mut WorldState) -> usize {
        let mut sids: Vec<u32> = self.bots.keys().copied().filter(|s| !self.hired(*s)).collect();
        sids.sort_unstable();
        let pool = std::mem::take(&mut self.pool);
        let n = sids.len() + pool.len();
        for row in &pool {
            self.erase(world, row).await;
        }
        for sid in sids {
            self.reset(world, st, sid).await;
        }
        n
    }

    /// Personnage (hors du monde) marqué supprimé.
    pub async fn erase(&mut self, world: &World, row: &BotRow) {
        match persistence::forget(&world.ctx.db, row.character_id).await {
            Ok(()) => {
                self.metrics.resets += 1;
                info!("[archbot] {} (niveau {}) remis à zéro : personnage supprimé, un autre prendra sa place", row.name, row.level);
            }
            Err(e) => {
                self.metrics.record_error();
                warn!("[archbot] {} : remise à zéro : {e:#}", row.name);
            }
        }
    }

    async fn take_out(&mut self, world: &World, st: &mut WorldState, sid: u32, reset: bool) {
        let Some(mut entry) = self.bots.remove(&sid) else { return };
        // Niveau atteint : la réserve s'en sert pour `ArchBot.ResetLevel`.
        if let Some(p) = st.players.get(&sid) {
            entry.row.level = p.ch.level;
        }
        super::bot_parties::forget(self, sid);
        let (kills, deaths) = (entry.brain.stats.kills, entry.brain.stats.deaths);
        lifecycle::leave(&world.ctx, st, sid).await;
        if let Err(e) = persistence::touch(&world.ctx.db, entry.cid, kills, deaths).await {
            warn!("[archbot] {} : enregistrement : {e:#}", entry.name);
        }
        if reset {
            self.erase(world, &entry.row).await;
        } else if self.cfg.persist_characters {
            self.pool.push(entry.row);
        } else if let Err(e) = persistence::forget(&world.ctx.db, entry.cid).await {
            warn!("[archbot] {} : suppression : {e:#}", entry.name);
        }
        self.metrics.despawned += 1;
        info!("[archbot] {} quitte le monde ({} bot(s))", entry.name, self.bots.len());
    }

    pub async fn despawn_all(&mut self, world: &World, st: &mut WorldState) {
        let mut sids: Vec<u32> = self.bots.keys().copied().collect();
        sids.sort_unstable();
        for sid in sids {
            self.despawn(world, st, sid).await;
        }
    }

    /// Un tour de la boucle d'IA.
    pub async fn tick(&mut self, world: &std::sync::Arc<World>, st: &mut WorldState) {
        let started = Instant::now();
        let now = started;
        self.tick += 1;
        if let Some(bridge) = self.claude.as_mut() {
            bridge.drain(st, self.cfg.chatter, &mut self.metrics);
        }
        // Bots dont le personnage a disparu du monde (expulsé, remplacé) : oubliés.
        let gone: Vec<u32> = self.bots.keys().copied().filter(|sid| !st.players.get(sid).is_some_and(|p| p.in_game)).collect();
        for sid in gone {
            if let Some(e) = self.bots.remove(&sid) {
                warn!("[archbot] {} n'est plus en jeu : retiré du gestionnaire", e.name);
                if self.cfg.persist_characters {
                    self.pool.push(e.row);
                }
            }
        }
        // Horaire de population : la cible suit l'heure locale, par petits pas (le pourcentage glisse d'une heure
        // à la suivante) ; les bots en trop partent au calme, comme pour `/bot population`.
        if let Some((pct, h, mi)) = self.schedule_now() {
            let target = archbot::population::scheduled_target(self.base_population, pct).min(self.cfg.max_bots);
            if target != self.target_population {
                info!("[archbot] horaire {h:02}h{mi:02} ({pct:.0} % de {}) : population visée {} → {target}", self.base_population, self.target_population);
                self.target_population = target;
            }
        }
        // Population autonome.
        if self.cfg.autonomous && self.autonomous_count() < self.target_population && self.bots.len() < self.cfg.max_bots && self.pacer.take(now) {
            let t = Instant::now();
            let entered = self.spawn_one(world, st).await;
            self.metrics.record_phase("entrée", t.elapsed());
            match entered {
                Ok(_) => {}
                Err(e) => {
                    self.metrics.record_error();
                    warn!("[archbot] entrée d'un bot : {e:#}");
                }
            }
        }
        // Population visée en baisse (/bot population n) : les bots autonomes en trop se déconnectent comme des joueurs
        // (groupe quitté, position enregistrée, personnage rendu à la réserve), au calme d'abord, deux par tour au plus ;
        // ceux qui combattent ou sont morts ne partent qu'après 30 s sans bot au calme.
        let surplus = self.autonomous_count().saturating_sub(self.target_population);
        if surplus == 0 {
            self.surplus_since = None;
        } else {
            let candidates: Vec<archbot::population::Leaver> = self
                .bots
                .iter()
                .filter(|(sid, _)| !self.hired(**sid))
                .filter_map(|(sid, _)| st.players.get(sid).map(|p| archbot::population::Leaver { id: *sid, in_combat: now < p.timers.combat_until, dead: p.dead }))
                .collect();
            let since = *self.surplus_since.get_or_insert(now);
            let patience_out = now.duration_since(since) >= SURPLUS_PATIENCE;
            let leaving = archbot::population::leavers(&candidates, self.autonomous_count(), self.target_population, 2, patience_out);
            if !leaving.is_empty() {
                self.surplus_since = None;
            }
            for sid in leaving {
                self.despawn(world, st, sid).await;
            }
        }
        // Rotation : un bot autonome en fin de session, hors combat, cède sa place.
        let rotate: Vec<u32> = self
            .bots
            .iter()
            .filter(|(sid, e)| !self.hired(**sid) && e.session_end.is_some_and(|t| now >= t) && st.players.get(sid).is_some_and(|p| now >= p.timers.combat_until && !p.dead))
            .map(|(s, _)| *s)
            .take(1)
            .collect();
        for sid in rotate {
            self.despawn(world, st, sid).await;
        }
        // Remise à zéro (`ArchBot.ResetLevel`) : un bot autonome au niveau voulu, au calme et sans joueur dans son groupe,
        // un par minute au plus pour que la population ne change pas d'un coup.
        if self.cfg.reset_level > 0 && self.next_reset.is_none_or(|t| now >= t) {
            let due = self
                .bots
                .keys()
                .copied()
                .filter(|sid| !self.hired(*sid) && !self.with_human(st, *sid))
                .filter(|sid| st.players.get(sid).is_some_and(|p| archbot::population::due_for_reset(p.ch.level, self.cfg.reset_level) && now >= p.timers.combat_until && !p.dead))
                .min();
            if let Some(sid) = due {
                self.next_reset = Some(now + RESET_EVERY);
                self.reset(world, st, sid).await;
            }
        }
        // Invitations de groupe reçues par des bots : acceptées (un vrai joueur invite un bot).
        if self.cfg.allow_party {
            let pending: Vec<(u32, u32)> = st.parties.invitations.iter().flat_map(|(from, list)| list.iter().map(move |to| (*from, *to))).collect();
            for (from, to) in pending {
                if let Some(bsid) = self.sid_of(to) {
                    if let Err(e) = actions::accept_party_invitation(&world.ctx, st, bsid, from) {
                        warn!("[archbot] invitation : {e:#}");
                    }
                }
            }
        }
        // Groupes de bots : fins, départs, nouveaux groupes (toutes les 30 s).
        let t = Instant::now();
        super::bot_parties::update(&world.ctx, st, self, now);
        self.metrics.record_phase("groupes", t.elapsed());
        let t = Instant::now();
        let first = self.cfg.hunting_grounds && self.grounds.is_none();
        // Pensée : une tranche des bots par tour.
        let mut sids: Vec<u32> = self.bots.keys().copied().collect();
        sids.sort_unstable();
        let n = sids.len();
        let slices = n.div_ceil(self.cfg.bots_per_tick.max(1)).max(1) as u64;
        let my_slice = self.tick % slices;
        if self.cfg.hunting_grounds && self.grounds.is_none() {
            let g = grounds::Grounds::build(&world.ctx, st);
            info!("[archbot] {} terrain(s) de chasse tirés des points d'apparition des monstres", g.list.len());
            self.grounds = Some(std::sync::Arc::new(g));
            let t = grounds::Threats::build(st);
            info!("[archbot] {} segment(s) gardés par des monstres qui attaquent d'eux-mêmes", t.len());
            self.threats = Some(std::sync::Arc::new(t));
        }
        let terrain = perception::MapTerrain { ctx: &world.ctx, threats: self.threats.clone() };
        if self.cfg.shopping && self.merchants.is_none() {
            let m = merchant::Merchants::build(&world.ctx);
            info!("[archbot] {} marchand(s) de potions, dont {} vendent des munitions", m.list.len(), m.list.iter().filter(|x| !x.ammo.is_empty()).count());
            self.merchants = Some(m);
        }
        if (self.cfg.buy_gear || self.cfg.companion_buy_gear) && self.gear_shops.is_none() {
            let g = super::gear::GearShops::build(&world.ctx);
            info!("[archbot] {} marchand(s) d'équipement", g.list.len());
            self.gear_shops = Some(g);
        }
        if self.cfg.repairs && self.repairers.is_none() {
            let r = repairs::Repairers::build(&world.ctx);
            info!("[archbot] {} réparateur(s)", r.list.len());
            self.repairers = Some(r);
        }
        if self.cfg.portals && self.cfg.hunting_grounds && self.portals.is_none() {
            let n = portals::PortalNet::build(&world.ctx);
            info!("[archbot] {} trajet(s) en portail utilisables, {} enchaînement(s) possibles", n.edges.len(), n.links());
            self.portals = Some(n);
        }
        if self.cfg.quests && self.quests.is_none() {
            let objs = quests::quest_objects(&world.ctx).await;
            let personal = quests::personal_quests(&world.ctx).await;
            let b = quests::QuestBoard::build(&world.ctx, st, &objs, &personal);
            let from_objects = b.givers.iter().filter(|g| g.object.is_some()).count();
            info!("[archbot] {} PNJ de quête et {from_objects} objet(s) du monde qui donnent ou reprennent des quêtes, {} quête(s) à la portée des bots (dont {} personnelles), {} objet(s) du monde où ramasser, {} objet(s) de quête en boutique", b.givers.len() - from_objects, b.suitable.len(), b.personal.len(), b.objects.len(), b.vendors.len());
            self.quests = Some(b);
        }
        if first {
            self.metrics.record_phase("recensement", t.elapsed());
        }
        let mut thought = 0usize;
        for (i, sid) in sids.into_iter().enumerate() {
            if (i as u64) % slices != my_slice {
                continue;
            }
            let (home, master) = match self.bots.get(&sid) {
                Some(e) => (e.home, e.brain.companion().map(|c| c.master)),
                None => continue,
            };
            if let Some(mut visit) = self.bots.get(&sid).and_then(|e| e.visit) {
                let t = Instant::now();
                let done = merchant::shop(world, st, sid, &mut visit).await.unwrap_or_else(|e| {
                    self.metrics.record_error();
                    warn!("[archbot] #{sid} chez le marchand : {e:#}");
                    true
                });
                self.metrics.record_phase("marchand", t.elapsed());
                if let Some(e) = self.bots.get_mut(&sid) {
                    e.visit = (!done).then_some(visit);
                }
                if !done {
                    continue;
                }
            }
            let t = Instant::now();
            let mut searched = false;
            // Compagnon : marchands et réparateur proches seulement (`ArchBot.CompanionErrands`), refaits toutes les 15 s
            // (il se déplace avec son maître).
            if let (Some(e), Some(pl)) = (self.bots.get_mut(&sid), st.players.get(&sid)) {
                if master.is_some() && self.cfg.companion_errands && e.grounds_for.is_none_or(|(lv, at)| lv != pl.ch.level || now.duration_since(at) >= Duration::from_secs(15)) {
                    let reach = archbot::ai::brain::COMPANION_SHOP_RANGE * 1.5;
                    e.merchant = self.merchants.as_ref().and_then(|m| m.for_player(&world.ctx, pl, reach));
                    e.repairer = self.repairers.as_ref().and_then(|r| r.nearest(perception::to_pos(pl.ch.pos()), reach));
                    e.gear = self.gear_shops.as_ref().filter(|_| self.cfg.companion_buy_gear).and_then(|g| g.for_player(&world.ctx, pl, reach));
                    e.grounds_for = Some((pl.ch.level, now));
                    searched = true;
                }
            }
            // Terrains de chasse de son niveau (bots autonomes), refaits à chaque niveau gagné et chaque minute.
            if let (Some(e), Some(pl)) = (self.bots.get_mut(&sid), st.players.get(&sid)) {
                if master.is_none() && e.grounds_for.is_none_or(|(lv, at)| lv != pl.ch.level || now.duration_since(at) >= SEARCH_EVERY) {
                    // Fenêtre de niveau selon la prudence du bot : plus basse après des morts.
                    let (below, above) = e.brain.caution().level_window(&self.cfg);
                    if let Some(g) = &self.grounds {
                        e.grounds = g.for_level(pl.ch.level, below, above, perception::to_pos(pl.ch.pos()), self.cfg.max_travel_units);
                    }
                    e.merchant = self.merchants.as_ref().and_then(|m| m.for_player(&world.ctx, pl, self.cfg.max_travel_units));
                    e.repairer = self.repairers.as_ref().and_then(|r| r.nearest(perception::to_pos(pl.ch.pos()), self.cfg.max_travel_units));
                    e.gear = self.gear_shops.as_ref().and_then(|g| g.for_player(&world.ctx, pl, self.cfg.max_travel_units));
                    let here = perception::to_pos(pl.ch.pos());
                    let far = self.cfg.max_travel_units * archbot::world::FAR_TRAVEL;
                    let routes = |wide: Option<&mut dyn FnMut(Pos) -> Option<(f64, Pos)>>| match (&self.portals, &self.grounds) {
                        (Some(n), Some(g)) => n.routes(&world.ctx, g, pl.ch.level, below, above, pl.factors.ftype[0] as i64, here, pl.ch.money, wide),
                        _ => Vec::new(),
                    };
                    e.portal_routes = routes(None);
                    let mut retry = false;
                    // Rien à sa mesure par ici, ou rien de ce qui est proposé ne l'a mené à une proie : plus loin.
                    e.lost = e.grounds.is_empty();
                    let nothing = e.lost && e.portal_routes.is_empty();
                    // Déjà en route : la recherche, plus longue, attend l'arrivée.
                    let under_way = e.brain.travel().is_some() || e.brain.portal().is_some();
                    if !under_way && (nothing || e.portal_routes.is_empty() && e.brain.dry() >= LOST_AFTER) {
                        let (mut waiting, level, walks) = (false, pl.ch.level, &mut self.walks);
                        let mut near = |from: Pos| {
                            let (g, w) = (self.grounds.as_ref()?, world.clone());
                            let v = walks.for_level(g, level, below, above, from, far, move |x, z| w.ctx.map.is_blocked(x, z));
                            waiting |= v.is_none();
                            v
                        };
                        let on_foot = if nothing { near(here) } else { None };
                        let by_portal = routes(Some(&mut |from| near(from)?.first().copied()));
                        // Distances encore en calcul : rien n'est proposé avant de pouvoir comparer.
                        if waiting {
                            retry = true;
                        } else {
                            e.grounds.extend(on_foot.into_iter().flatten().map(|(_, p)| p));
                            e.portal_routes = by_portal;
                        }
                    }
                    e.quest_offer = self.quests.as_ref().and_then(|b| b.offer(&world.ctx, pl, self.cfg.max_travel_units, above));
                    e.grounds_for = Some((pl.ch.level, if retry { now.checked_sub(SEARCH_EVERY - SEARCH_RETRY).unwrap_or(now) } else { now }));
                    searched = true;
                }
            }
            if let (Some(e), Some(pl)) = (self.bots.get_mut(&sid), st.players.get(&sid)) {
                let at = (pl.quests.active.len(), pl.quests.done.len());
                if master.is_none() && at != e.quests_at {
                    e.quests_at = at;
                    if !searched {
                        let (_, above) = e.brain.caution().level_window(&self.cfg);
                        e.quest_offer = self.quests.as_ref().and_then(|b| b.offer(&world.ctx, pl, self.cfg.max_travel_units, above));
                        searched = true;
                    }
                }
            }
            if searched {
                self.metrics.record_phase("recherche", t.elapsed());
            }
            let t = Instant::now();
            let actions = {
                let Some(mut p) = perception::build(&world.ctx, st, sid, home, master, &self.cfg, now, &terrain) else { continue };
                if master.is_some() && self.cfg.companion_errands {
                    p.merchant = self.bots.get(&sid).and_then(|e| e.merchant);
                    p.repairer = self.bots.get(&sid).and_then(|e| e.repairer);
                    p.gear = self.bots.get(&sid).and_then(|e| e.gear);
                }
                if master.is_none() {
                    p.hunting_grounds = self.bots.get(&sid).map(|e| e.grounds.clone()).unwrap_or_default();
                    p.merchant = self.bots.get(&sid).and_then(|e| e.merchant);
                    p.repairer = self.bots.get(&sid).and_then(|e| e.repairer);
                    p.gear = self.bots.get(&sid).and_then(|e| e.gear);
                    // Le chef d'un groupe de bots ne prend pas de portail : ses compagnons ne pourraient pas le suivre.
                    if !self.bot_parties.leads(sid) {
                        p.portal_routes = self.bots.get(&sid).map(|e| e.portal_routes.clone()).unwrap_or_default();
                    }
                    p.quest_offer = self.bots.get(&sid).and_then(|e| e.quest_offer);
                    if self.cfg.travel_scrolls {
                        p.scrolls = super::scrolls::view(&world.ctx, st, sid);
                    }
                    if let (Some(b), Some(pl)) = (&self.quests, st.players.get(&sid)) {
                        p.quests = b.views(&world.ctx, pl);
                        // Récolte pour une quête : les monstres qui donnent l'objet comptent comme proies de quête, et le
                        // cadavre le plus proche à récolter.
                        if self.cfg.quests {
                            let wanted = b.harvest_wanted(&world.ctx, pl);
                            if !wanted.is_empty() {
                                for m in p.monsters.iter_mut().filter(|m| !m.quest) {
                                    m.quest = st.monsters.get(m.id).is_some_and(|x| wanted.contains(&x.tid));
                                }
                                p.corpse = b.corpse(&world.ctx, st, sid, self.cfg.scan_radius, now);
                            }
                        }
                    }
                }
                // Loin des vrais joueurs, un bot pense moins souvent, sauf en danger : potions et fuite n'attendent pas.
                let danger = p.me.in_combat && p.me.hp_ratio() < DANGER_BELOW;
                if !p.real_player_near && !danger && self.cfg.far_tick_divisor > 1 && (self.tick / slices) % self.cfg.far_tick_divisor as u64 != 0 {
                    continue;
                }
                self.metrics.record_phase("perception", t.elapsed());
                let t = Instant::now();
                let e = self.bots.get_mut(&sid).unwrap();
                let out = e.brain.think(&p, &self.cfg);
                self.metrics.record_phase("pensée", t.elapsed());
                out
            };
            thought += 1;
            for a in actions {
                if let archbot::Action::Shop { hp_potions, mp_potions, ammo } = a {
                    self.metrics.record_action(a.kind());
                    if let Some(e) = self.bots.get_mut(&sid) {
                        e.visit = Some(merchant::Visit { hp: hp_potions, mp: mp_potions, ammo, ..Default::default() });
                    }
                    continue;
                }
                let (kind, t) = (a.kind(), Instant::now());
                if let Err(e) = actions::execute(world, st, sid, a, &mut self.metrics, self.cfg.debug, self.quests.as_ref()).await {
                    self.metrics.record_error();
                    warn!("[archbot] #{sid} : {e:#}");
                }
                self.metrics.record_phase(kind, t.elapsed());
            }
            if let Some(e) = self.bots.get_mut(&sid) {
                let s = e.brain.stats;
                self.metrics.kills += (s.kills - e.counted.0) as u64;
                self.metrics.deaths += (s.deaths - e.counted.1) as u64;
                if s.deaths > e.counted.1 {
                    // Terrains refaits tout de suite, à la mesure de sa nouvelle prudence.
                    e.grounds_for = None;
                    if self.cfg.learn_from_deaths && e.brain.companion().is_none() {
                        let (below, above) = e.brain.caution().level_window(&self.cfg);
                        let level = st.players.get(&sid).map(|p| p.ch.level).unwrap_or(1);
                        info!("[archbot] {} est mort : endroit évité, prudence {} (monstres de niveau {} à {})", e.name, e.brain.caution().notch(), (level - below).max(1), (level + above).max(1));
                    }
                }
                self.metrics.level_ups += (s.level_ups - e.counted.2) as u64;
                self.metrics.exp_gained = self.metrics.exp_gained.saturating_add(s.exp_gained - e.counted.3);
                e.counted = (s.kills, s.deaths, s.level_ups, s.exp_gained);
                if s.ally_heals > e.heals_seen {
                    self.metrics.ally_heals += (s.ally_heals - e.heals_seen) as u64;
                    e.heals_seen = s.ally_heals;
                }
                if s.purges > e.purges_seen {
                    self.metrics.purges += (s.purges - e.purges_seen) as u64;
                    e.purges_seen = s.purges;
                }
                if s.buffs > e.buffs_seen {
                    self.metrics.buffs += (s.buffs - e.buffs_seen) as u64;
                    e.buffs_seen = s.buffs;
                }
                if s.repairs > e.repairs_seen {
                    self.metrics.repairs += (s.repairs - e.repairs_seen) as u64;
                    e.repairs_seen = s.repairs;
                }
                let q = (s.quests_taken, s.quests_done, s.quests_abandoned);
                if q != e.quests_seen {
                    self.metrics.quests_taken += q.0.saturating_sub(e.quests_seen.0) as u64;
                    self.metrics.quests_done += q.1.saturating_sub(e.quests_seen.1) as u64;
                    self.metrics.quests_abandoned += q.2.saturating_sub(e.quests_seen.2) as u64;
                    e.quests_seen = q;
                }
                if s.portal_trips > e.portal_trips_seen {
                    self.metrics.portal_trips += (s.portal_trips - e.portal_trips_seen) as u64;
                    e.portal_trips_seen = s.portal_trips;
                }
                if s.shop_visits > e.shops_seen {
                    self.metrics.shop_visits += (s.shop_visits - e.shops_seen) as u64;
                    e.shops_seen = s.shop_visits;
                }
                if s.grounds_left > e.grounds_left_seen {
                    e.grounds_left_seen = s.grounds_left;
                    info!("[archbot] {} fuit trop souvent ici : endroit évité, prudence {}", e.name, e.brain.caution().notch());
                }
                if s.ways_out > e.ways_out_seen {
                    e.ways_out_seen = s.ways_out;
                    if let Some(pl) = st.players.get(&sid) {
                        let here = perception::to_pos(pl.ch.pos());
                        let to = e.brain.goal().unwrap_or(here);
                        info!("[archbot] {} était enfermé en {:.0}, {:.0} : il rejoint le sol libre en {:.0}, {:.0} ({:.0} unités)", e.name, here.x, here.z, to.x, to.z, to.dist2d(here));
                    }
                }
                if s.relocations > e.relocations_seen {
                    self.metrics.relocations += (s.relocations - e.relocations_seen) as u64;
                    e.relocations_seen = s.relocations;
                    if let (Some(t), Some(pl)) = (e.brain.travel(), st.players.get(&sid)) {
                        info!("[archbot] {} (niveau {}) part chasser vers {:.0}, {:.0} ({:.0} unités)", e.name, pl.ch.level, t.x, t.z, t.dist2d(perception::to_pos(pl.ch.pos())));
                    } else if let (Some(r), Some(pl)) = (e.brain.portal(), st.players.get(&sid)) {
                        let here = perception::to_pos(pl.ch.pos());
                        let by = match r.hops().len() {
                            1 => "un portail".to_string(),
                            n => format!("{n} portails"),
                        };
                        info!("[archbot] {} (niveau {}) part chasser vers {:.0}, {:.0} par {by} ({:.0} unités à pied jusqu'au portail, {:.0} à vol d'oiseau)", e.name, pl.ch.level, r.ground.x, r.ground.z, r.depart.dist2d(here), r.ground.dist2d(here));
                    }
                }
            }
        }
        self.metrics.set_states(self.bots.values().map(|e| e.brain.state));
        self.metrics.record_tick(started.elapsed(), thought);
        if self.cfg.debug && self.tick % 20 == 0 {
            info!("[archbot] {}", self.metrics.report().replace('\n', " | "));
        }
        // Mise au point : chaque minute, ce que fait chaque bot.
        if self.cfg.debug && self.tick % (60_000 / self.cfg.ai_interval_ms.max(1)).max(1) == 0 {
            for (sid, e) in &self.bots {
                if let Some(pl) = st.players.get(sid) {
                    let here = perception::to_pos(pl.ch.pos());
                    let free = archbot::movement::pathfinding::reachable(&terrain, here, 2000);
                    info!("[archbot] état de {} (niveau {}) : {} ; sol {}, {free} case(s) accessibles, {} terrain(s) à pied et {} par portail", e.name, pl.ch.level, e.brain.trace_line(here, now), if archbot::world::Terrain::is_blocked(&terrain, here.x as f64, here.z as f64) { "bloqué" } else { "libre" }, e.grounds.len(), e.portal_routes.len());
                }
            }
        }
    }
}

/// Lance la boucle d'IA.
pub fn spawn_ticker(sh: Arc<Shared>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(sh.cfg.ai_interval());
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let mut st = sh.world.state.lock().await;
            let mut m = sh.manager.lock().await;
            m.tick(&sh.world, &mut st).await;
        }
    });
}
