//! Cerveau d'un bot : décide des actions d'un tour à partir d'une perception.
//!
//! Priorités d'un tour, de la plus haute à la plus basse :
//! mort / résurrection → fuite → potions → combat (riposte, puis cible selon le mode) → butin →
//! progression (équipement, compétences) → repos → suivi (compagnon) ou exploration (autonome).
//! Chaque décision ne s'appuie que sur la [`Perception`] : aucune donnée du serveur n'est devinée.

use crate::ai::state::BotState;
use crate::combat::caution::{Caution, Pulse};
use crate::combat::support::{self, Ally};
use crate::combat::{classes, survival, targeting};
use crate::commands::{Command, HELP};
use crate::config::BotConfig;
use crate::movement::{pathfinding, NavStep, Navigator, ARRIVAL_TOLERANCE};
use crate::party;
use crate::world::{Action, ClassKind, EntityId, MonsterView, Perception, PortalRoute, Pos, PotionKind, SelfView, FAR_TRAVEL};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Attitude d'un compagnon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stance {
    /// N'attaque jamais de lui-même.
    Passive,
    /// Défend son maître et attaque la cible de celui-ci.
    #[default]
    Defensive,
    /// En plus, attaque les monstres proches du maître.
    Aggressive,
}

impl Stance {
    pub fn name(self) -> &'static str {
        match self {
            Stance::Passive => "passive",
            Stance::Defensive => "defensive",
            Stance::Aggressive => "aggressive",
        }
    }
}

/// Ordre de position d'un compagnon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Follow,
    Stay(Pos),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Companion {
    pub master: EntityId,
    pub master_name: String,
    pub stance: Stance,
    pub follow_distance: f64,
    pub order: Order,
    /// Place dans la formation (index, nombre de compagnons du même maître).
    pub slot: (usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Autonomous,
    Companion(Companion),
}

/// Compteurs d'un cerveau.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrainStats {
    pub transitions: u32,
    pub kills: u32,
    pub deaths: u32,
    pub flees: u32,
    /// Terrains quittés après des fuites répétées.
    pub grounds_left: u32,
    pub loots: u32,
    pub explorations: u32,
    pub stuck: u32,
    /// Sorties d'un sol bloqué ou d'une poche fermée.
    pub ways_out: u32,
    /// Départs vers un terrain de chasse de son niveau (voir `ArchBot.HuntingGrounds`).
    pub relocations: u32,
    /// Terrains proposés quittés sans y avoir vu de proie.
    pub empty_grounds: u32,
    /// Trajets en portail réussis.
    pub portal_trips: u32,
    /// Téléportations par parchemin réussies (retour au village, aller-retour, retour à l'endroit quitté).
    pub scroll_trips: u32,
    /// Passages chez un marchand (vente du butin, achat de potions).
    pub shop_visits: u32,
    /// Passages chez un réparateur.
    pub repairs: u32,
    /// Passages chez un marchand pour acheter de l'équipement.
    pub gear_visits: u32,
    /// Quêtes prises, rendues (récompense reçue), abandonnées.
    pub quests_taken: u32,
    pub quests_done: u32,
    pub quests_abandoned: u32,
    /// Ramassages sur un objet du monde pour une quête.
    pub quest_gathers: u32,
    /// Achats d'un objet de quête chez un marchand.
    pub quest_purchases: u32,
    /// Récoltes sur un cadavre pour une quête, et passages pour s'y préparer (compétence, outil).
    pub harvests: u32,
    pub harvest_preps: u32,
    /// Fabrications lancées pour une quête (réussies ou non).
    pub crafts: u32,
    /// Soins lancés sur un allié, renforcements lancés (sur soi ou un allié).
    pub ally_heals: u32,
    /// Purges lancées sur un allié.
    pub purges: u32,
    pub buffs: u32,
    /// Niveaux gagnés depuis l'entrée en jeu.
    pub level_ups: u32,
    /// Expérience gagnée et perdue (pénalité de mort) depuis l'entrée en jeu, en 64 bits.
    pub exp_gained: u64,
    pub exp_lost: u64,
}

/// Délais internes.
const LOOT_TIMEOUT: Duration = Duration::from_secs(15);
const LOOT_BACKOFF: Duration = Duration::from_secs(20);
const TARGET_TIMEOUT: Duration = Duration::from_secs(25);
const BLACKLIST_FOR: Duration = Duration::from_secs(90);
const EQUIP_EVERY: Duration = Duration::from_secs(30);
const LEARN_EVERY: Duration = Duration::from_secs(60);
/// Un soin ou un renforcement lancé n'est pas relancé sur la même cible avant ce délai (plus l'incantation) : le temps
/// que son effet apparaisse, ou qu'un refus du serveur ne tourne pas en boucle.
const HEAL_RETRY: Duration = Duration::from_secs(2);
const BUFF_RETRY: Duration = Duration::from_secs(8);
/// Un allié blessé plus loin que cela n'est pas rejoint pour un soin.
const HEAL_REACH: f64 = 3000.0;
const FLEE_CLEAR_AFTER: Duration = Duration::from_secs(3);
/// Explorations de suite sans proie de sa fenêtre de niveau avant de chercher un autre terrain de chasse.
const RELOCATE_AFTER: u32 = 3;
/// Longueur d'une étape du voyage vers un terrain de chasse (le chemin de chaque étape est planifié à part).
const TRAVEL_LEG: f64 = 8000.0;
/// Étape d'un long trajet tenue pour passée à cette distance.
const ROUTE_REACH: f64 = 600.0;
/// Une destination plus lointaine que cela est écartée si la recherche n'y trouve aucun chemin ; plus près, le bot avance
/// au plus droit.
const BLIND_TRAVEL: f64 = 24_000.0;
/// Terrains écartés avec une destination sans chemin : ses voisins n'en ont pas non plus.
const UNREACHABLE_RADIUS: f64 = 12_000.0;
/// Délai entre deux recherches d'une sortie (sol bloqué, poche fermée).
const WAY_OUT_EVERY: Duration = Duration::from_secs(10);
/// Étapes sans chemin ou bloquées avant d'abandonner un terrain de chasse, et durée de son écart.
const TRAVEL_FAILS: u32 = 3;
const REFUSE_GROUND_FOR: Duration = Duration::from_secs(600);
/// Distance au portail de départ à laquelle le bot s'en sert (le serveur répond à 1600).
const PORTAL_REACH: f64 = 1200.0;
/// Un trajet en portail sans arrivée au bout de ce délai a échoué.
const PORTAL_WAIT: Duration = Duration::from_secs(6);
/// Un itinéraire par portail est préféré à la marche s'il est au moins aussi court divisé par ce facteur.
const PORTAL_GAIN: f64 = 1.5;
/// Un parchemin de voyage sert pour une course au-delà de cette distance, dont le village est au moins trois fois plus
/// près.
const SCROLL_MIN_DISTANCE: f64 = 15_000.0;
/// Un parchemin lu sans téléportation au bout de ce délai a été refusé (combat, région, objet) : pas d'autre avant
/// `SCROLL_RETRY`.
const SCROLL_WAIT: Duration = Duration::from_secs(8);
const SCROLL_RETRY: Duration = Duration::from_secs(600);
/// Entre deux courses de quête (prise ou remise).
const QUEST_COOLDOWN: Duration = Duration::from_secs(20);
/// Une quête prise ou rendue sans effet est laissée de côté ce temps-là.
const QUEST_SKIP: Duration = Duration::from_secs(600);
/// Une quête qui n'avance pas assez est abandonnée au bout de ce temps.
const QUEST_GIVE_UP: Duration = Duration::from_secs(45 * 60);
/// Une quête abandonnée n'est pas reprise avant ce temps.
const QUEST_SKIP_ABANDONED: Duration = Duration::from_secs(2 * 3600);
/// Entre deux ramassages de quête ; ramassages au plus pour une quête en dix minutes avant de la laisser dix minutes.
const GATHER_COOLDOWN: Duration = Duration::from_secs(2);
const GATHER_TRIES: usize = 12;
/// Barre de ramassage du client : le bot reste sur place ce temps-là.
const GATHER_TIME: Duration = Duration::from_secs(5);
/// Récolte d'un cadavre : distance d'où la lancer (le serveur accepte 250 unités plus sa marge), barre du client
/// (5,4 s) avant de récolter, délai avant de retenter un cadavre dont le lancement n'a rien donné.
const HARVEST_REACH: f64 = 200.0;
const HARVEST_TIME: Duration = Duration::from_millis(5600);
const HARVEST_RETRY: Duration = Duration::from_secs(30);
/// Entre deux fabrications pour une quête (le serveur répond tout de suite ; le sac se met à jour au tour suivant).
const CRAFT_EVERY: Duration = Duration::from_secs(3);
/// Distance au marchand pour commercer (le serveur accepte 600 unités plus sa marge).
const SHOP_REACH: f64 = 450.0;
/// Course chez le marchand : durée au plus, puis attente avant la suivante.
const ERRAND_TIMEOUT: Duration = Duration::from_secs(600);
const ERRAND_COOLDOWN: Duration = Duration::from_secs(300);
/// Course d'un compagnon : la boutique est à cette distance de son maître au plus (le maître est en ville), et à une
/// fois et demie de lui-même.
pub const COMPANION_SHOP_RANGE: f64 = 3000.0;
/// Course d'un compagnon abandonnée au-delà (il retourne suivre son maître).
const COMPANION_ERRAND_TIMEOUT: Duration = Duration::from_secs(180);
/// Entre deux achats d'équipement (réussis ou non) : le temps de gagner de quoi en payer d'autres.
const GEAR_COOLDOWN: Duration = Duration::from_secs(900);
const RESURRECT_RETRY: Duration = Duration::from_secs(5);
/// Rayon de « laisse » d'un compagnon offensif autour de son maître.
const AGGRESSIVE_LEASH: f64 = 1500.0;
/// Marge de portée (positions arrondies, cible qui bouge).
const REACH_MARGIN: f64 = 50.0;

pub struct Brain {
    pub state: BotState,
    pub mode: Mode,
    pub stats: BrainStats,
    /// Rôle dans un groupe de bots (tank, dégâts, soutien), et le chef du groupe est-il un tank.
    role: Option<party::Role>,
    leader_tank: bool,
    pub entered_at: Option<Instant>,
    pub reason: &'static str,
    nav: Navigator,
    target: Option<EntityId>,
    target_hp: (i32, Option<Instant>),
    blacklist: Vec<(EntityId, Instant)>,
    idle_until: Option<Instant>,
    last_potion: Option<Instant>,
    last_equip: Option<Instant>,
    last_learn: Option<Instant>,
    loot_since: Option<Instant>,
    loot_blocked_until: Option<Instant>,
    died_at: Option<Instant>,
    resurrect_asked: Option<Instant>,
    flee_clear_since: Option<Instant>,
    flee_point: Option<Pos>,
    /// Ordre « attack » reçu : la cible du maître est prise même en attitude passive.
    attack_order: bool,
    /// Terrain de chasse trouvé (dernier monstre tué) : centre de l'exploration à la place du point d'ancrage.
    camp: Option<Pos>,
    /// Arrivé sur un terrain proposé, le bot n'y a encore vu aucune proie à sa mesure.
    camp_empty: bool,
    /// Facteur du rayon d'exploration : grandit tant que les explorations ne croisent aucun monstre éligible
    /// (un village est sûr, il faut s'en éloigner pour chasser), retombe quand on en trouve.
    explore_scale: f64,
    /// Explorations de suite terminées sans proie de sa fenêtre de niveau en vue.
    dry: u32,
    /// Terrain de chasse vers lequel le bot voyage, et étapes manquées en route.
    travel: Option<Pos>,
    travel_fails: u32,
    /// Terrains de chasse écartés (inaccessibles) jusqu'à l'instant donné.
    refused: Vec<(Pos, Instant, f64)>,
    /// Course chez le marchand en cours (où l'aborder), son début, ses étapes manquées, et la prochaine permise.
    errand: Option<Pos>,
    errand_kind: Errand,
    errand_since: Option<Instant>,
    errand_fails: u32,
    /// Prochaine course permise, chez le marchand et chez le réparateur.
    next_errand: Option<Instant>,
    next_repair: Option<Instant>,
    /// Prochain achat d'équipement permis.
    next_gear: Option<Instant>,
    /// Itinéraire par portail suivi (marche vers le portail de départ), et trajet demandé dont on attend l'arrivée.
    portal: Option<PortalRoute>,
    portal_sent: Option<(Instant, PortalRoute)>,
    /// Parchemin lu dont on attend la téléportation (quand, d'où), et prochain parchemin permis après un refus.
    scroll_sent: Option<(Instant, Pos)>,
    next_scroll: Option<Instant>,
    /// Quêtes : prochaine course de quête permise, quêtes laissées de côté (jusqu'à quand), quêtes en cours vues (depuis
    /// quand, objectifs remplis).
    next_quest: Option<Instant>,
    quest_skip: Vec<(u32, Instant)>,
    quest_seen: Vec<(u32, Instant, bool, u64)>,
    /// Ramassages récents (quête, instant) et quêtes dont le ramassage est laissé de côté (jusqu'à quand).
    gather_tries: Vec<(u32, Instant)>,
    gather_skip: Vec<(u32, Instant)>,
    /// Récolte en cours (cadavre, lancée quand) et cadavres déjà tentés (jusqu'à quand ne pas y revenir).
    harvest: Option<(EntityId, Instant)>,
    harvest_tried: Vec<(EntityId, Instant)>,
    /// Lieux de préparation à la récolte déjà visités (jusqu'à quand ne pas y revenir).
    prep_tried: Vec<(Pos, Instant)>,
    /// Prochaine fabrication permise.
    next_craft: Option<Instant>,
    /// Soins et renforcements récents (compétence, cible, jusqu'à quand ne pas les relancer).
    support_tries: Vec<(u32, EntityId, Instant)>,
    /// Morts retenues (lieux évités, crans de prudence), combat mesuré, et membres du groupe vus morts (une mort ne compte
    /// qu'une fois).
    caution: Caution,
    pulse: Pulse,
    mourned: Vec<EntityId>,
    /// Un chemin a manqué depuis le dernier contrôle d'enfermement, et l'heure de ce contrôle.
    no_route: bool,
    way_out_at: Option<Instant>,
    /// Long trajet en cours : sa destination et les étapes qui restent (vide : aucun chemin d'un bout à l'autre, le bot
    /// avance au plus droit).
    route: Option<(Pos, VecDeque<Pos>)>,
    /// Aucun chemin connu vers la destination lointaine : elle est écartée au premier échec, avec ses environs.
    unreachable: bool,
    /// Dernier (niveau, expérience cumulée) vu : base des gains d'expérience.
    progress: Option<(i32, u64)>,
    rng: StdRng,
}

/// Voyage choisi vers un terrain de chasse : à pied, ou par un portail.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Walk(Pos),
    Portal(PortalRoute),
}

/// Motif d'une course : marchand (potions, butin), réparateur (équipement usé), PNJ qui donne une quête ou qui la
/// reprend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Errand {
    Shop,
    Repair,
    TakeQuest(u32),
    TurnIn(u32),
    Gather(u32),
    Buy(u32),
    Gear,
    /// Se préparer à récolter pour la quête (compétence, outil).
    Prep(u32),
}

impl Errand {
    /// Raison affichée pendant le trajet.
    fn reason(self) -> &'static str {
        match self {
            Errand::Shop => "shop",
            Errand::Repair => "repair",
            Errand::Gear => "gear",
            Errand::TakeQuest(_) | Errand::TurnIn(_) => "quest",
            Errand::Gather(_) => "gather",
            Errand::Buy(_) => "quest shop",
            Errand::Prep(_) => "harvest prep",
        }
    }
}

/// Facteur d'exploration au plus (× ExploreRadius).
const MAX_EXPLORE_SCALE: f64 = 6.0;

impl Brain {
    /// `seed` : identifiant du bot, pour des tirages reproductibles.
    pub fn new(seed: u64) -> Self {
        Brain {
            state: BotState::Idle,
            mode: Mode::Autonomous,
            stats: BrainStats::default(),
            role: None,
            leader_tank: false,
            entered_at: None,
            reason: "new",
            nav: Navigator::new(),
            target: None,
            target_hp: (0, None),
            blacklist: Vec::new(),
            idle_until: None,
            last_potion: None,
            last_equip: None,
            last_learn: None,
            loot_since: None,
            loot_blocked_until: None,
            died_at: None,
            resurrect_asked: None,
            flee_clear_since: None,
            flee_point: None,
            attack_order: false,
            camp: None,
            camp_empty: false,
            explore_scale: 1.0,
            dry: 0,
            travel: None,
            travel_fails: 0,
            refused: Vec::new(),
            errand: None,
            errand_kind: Errand::Shop,
            errand_since: None,
            errand_fails: 0,
            next_errand: None,
            next_repair: None,
            next_gear: None,
            portal: None,
            portal_sent: None,
            scroll_sent: None,
            next_scroll: None,
            next_quest: None,
            quest_skip: Vec::new(),
            quest_seen: Vec::new(),
            gather_tries: Vec::new(),
            gather_skip: Vec::new(),
            harvest: None,
            harvest_tried: Vec::new(),
            prep_tried: Vec::new(),
            next_craft: None,
            support_tries: Vec::new(),
            caution: Caution::default(),
            pulse: Pulse::default(),
            mourned: Vec::new(),
            no_route: false,
            way_out_at: None,
            route: None,
            unreachable: false,
            progress: None,
            rng: StdRng::seed_from_u64(seed),
        }
    }

    /// Explorations de suite sans proie à sa mesure.
    pub fn dry(&self) -> u32 {
        self.dry
    }

    /// But de la marche en cours.
    pub fn goal(&self) -> Option<Pos> {
        self.nav.goal()
    }

    /// Ce que le bot retient de ses morts.
    pub fn caution(&self) -> &Caution {
        &self.caution
    }

    /// Terrain de chasse courant (dernier monstre tué), s'il y en a un.
    pub fn camp(&self) -> Option<Pos> {
        self.camp
    }

    /// Terrain de chasse vers lequel le bot voyage, s'il y en a un.
    pub fn travel(&self) -> Option<Pos> {
        self.travel
    }

    /// Itinéraire par portail suivi (marche vers le portail de départ), s'il y en a un.
    pub fn portal(&self) -> Option<PortalRoute> {
        self.portal
    }

    /// Marchand ou réparateur vers lequel le bot se rend, s'il y en a un.
    pub fn errand(&self) -> Option<Pos> {
        self.errand
    }

    /// Motif de la course en cours.
    pub fn errand_kind(&self) -> Option<Errand> {
        self.errand.map(|_| self.errand_kind)
    }

    /// Facteur courant du rayon d'exploration.
    pub fn explore_scale(&self) -> f64 {
        self.explore_scale
    }

    pub fn target(&self) -> Option<EntityId> {
        self.target
    }

    /// But de la navigation en cours (exploration, fuite planifiée).
    pub fn navigation_goal(&self) -> Option<Pos> {
        self.nav.goal()
    }

    /// Course, trajet en portail ou voyage en cours (un bot occupé n'est pas groupé).
    pub fn busy(&self) -> bool {
        self.errand.is_some() || self.portal.is_some() || self.portal_sent.is_some()
    }

    pub fn is_companion(&self) -> bool {
        matches!(self.mode, Mode::Companion(_))
    }

    pub fn companion(&self) -> Option<&Companion> {
        match &self.mode {
            Mode::Companion(c) => Some(c),
            Mode::Autonomous => None,
        }
    }

    /// Change de mode : l'état repart d'Idle, la navigation et la cible sont oubliées.
    pub fn set_mode(&mut self, mode: Mode, now: Instant) {
        self.mode = mode;
        self.nav.clear();
        self.target = None;
        self.idle_until = None;
        self.attack_order = false;
        if !self.state.is_dead() {
            self.enter(BotState::Idle, now, "mode");
        }
    }

    /// Devient le compagnon de `master`.
    pub fn hire(&mut self, master: EntityId, master_name: &str, follow_distance: f64, slot: (usize, usize), now: Instant) {
        self.set_mode(Mode::Companion(Companion { master, master_name: master_name.to_string(), stance: Stance::Defensive, follow_distance, order: Order::Follow, slot }), now);
    }

    /// Redevient autonome autour de `home` (le point d'ancrage est tenu par l'hôte dans la perception).
    pub fn dismiss(&mut self, now: Instant) {
        self.set_mode(Mode::Autonomous, now);
        self.role = None;
        self.leader_tank = false;
    }

    /// Rôle dans un groupe de bots (`None` : hors groupe) ; `leader_tank` : le chef du groupe est un tank.
    pub fn set_party_role(&mut self, role: Option<party::Role>, leader_tank: bool) {
        self.role = role;
        self.leader_tank = leader_tank && role.is_some();
    }

    pub fn party_role(&self) -> Option<party::Role> {
        self.role
    }

    /// Applique une commande du maître ; rend la réponse à lui envoyer (si les bots parlent).
    pub fn command(&mut self, cmd: &Command, me_pos: Pos, _now: Instant) -> String {
        let Mode::Companion(c) = &mut self.mode else {
            return "Je ne suis le compagnon de personne.".into();
        };
        match cmd {
            Command::Follow(d) => {
                if let Some(d) = d {
                    c.follow_distance = d.clamp(100.0, 3000.0);
                }
                c.order = Order::Follow;
                self.nav.clear();
                format!("Je vous suis à {:.0} unités.", c.follow_distance)
            }
            Command::Stay => {
                c.order = Order::Stay(me_pos);
                self.nav.clear();
                "Je reste ici.".into()
            }
            Command::Come => {
                c.order = Order::Follow;
                self.nav.clear();
                "J'arrive.".into()
            }
            Command::Attack => {
                self.attack_order = true;
                "À l'attaque !".into()
            }
            Command::Stance(s) => {
                c.stance = *s;
                if *s == Stance::Passive {
                    self.target = None;
                    self.attack_order = false;
                }
                format!("Attitude : {}.", s.name())
            }
            Command::Stop => {
                self.target = None;
                self.attack_order = false;
                c.order = Order::Follow;
                "Je cesse le combat.".into()
            }
            Command::Status => self.status_line(),
            Command::Help => HELP.into(),
            Command::Hire | Command::Dismiss => String::new(),
        }
    }

    /// Ce que le bot fait et vers où, pour le journal de mise au point (`ArchBot.Debug`) : il explique un bot qui n'avance
    /// plus.
    pub fn trace_line(&self, p: Pos, now: Instant) -> String {
        let at = |t: Option<Pos>| t.map(|t| format!("{:.0}, {:.0} (à {:.0})", t.x, t.z, t.dist2d(p))).unwrap_or_else(|| "aucun".into());
        let since = self.entered_at.map(|t| now.saturating_duration_since(t).as_secs()).unwrap_or(0);
        format!(
            "{} ({}) depuis {since} s, en {:.0}, {:.0} ; but {}, camp {}, voyage {}, portail {}, course {}, explorations sans proie {}, prudence {}",
            self.state,
            self.reason,
            p.x,
            p.z,
            at(self.nav.goal()),
            at(self.camp),
            at(self.travel),
            at(self.portal.map(|r| r.depart)),
            self.errand.map(|e| format!("{} {}", self.errand_kind.reason(), at(Some(e)))).unwrap_or_else(|| "aucune".into()),
            self.dry,
            self.caution.notch()
        )
    }

    /// Une ligne d'état lisible.
    pub fn status_line(&self) -> String {
        let mode = match &self.mode {
            Mode::Autonomous => "autonome".to_string(),
            Mode::Companion(c) => format!("compagnon de {} ({}, {})", c.master_name, c.stance.name(), match c.order { Order::Follow => "suit".to_string(), Order::Stay(_) => "reste".to_string() }),
        };
        let mode = match self.role {
            Some(r) => format!("{mode}, rôle {} en groupe", r.name()),
            None => mode,
        };
        format!(
            "{mode}, état {} ({}), cible {}, {} victoire(s), {} mort(s), {} fuite(s), {} ramassage(s), {} changement(s) de terrain{}, {} trajet(s) en portail et {} par parchemin, {} passage(s) chez le marchand, {} chez le réparateur et {} pour de l'équipement{}, {} soin(s) d'allié et {} renforcement(s) lancés, {} quête(s) prise(s), {} rendue(s) et {} abandonnée(s), {} ramassage(s), {} récolte(s), {} fabrication(s) et {} achat(s) de quête, {} niveau(x) et {} point(s) d'expérience gagnés",
            self.state,
            self.reason,
            self.target.map(|t| format!("{t:#x}")).unwrap_or_else(|| "aucune".into()),
            self.stats.kills,
            self.stats.deaths,
            self.stats.flees,
            self.stats.loots,
            self.stats.relocations,
            self.travel.or(self.portal.map(|r| r.ground)).map(|t| format!(" (en route vers {:.0}, {:.0}{})", t.x, t.z, match self.portal.map(|r| r.hops().len()) { Some(1) => ", par un portail".to_string(), Some(n) => format!(", par {n} portails"), None => String::new() })).unwrap_or_default(),
            self.stats.portal_trips,
            self.stats.scroll_trips,
            self.stats.shop_visits,
            self.stats.repairs,
            self.stats.gear_visits,
            if self.errand.is_some() { " (en route)" } else { "" },
            self.stats.ally_heals,
            self.stats.buffs,
            self.stats.quests_taken,
            self.stats.quests_done,
            self.stats.quests_abandoned,
            self.stats.quest_gathers,
            self.stats.harvests,
            self.stats.crafts,
            self.stats.quest_purchases,
            self.stats.level_ups,
            self.stats.exp_gained
        )
    }

    /// Gains d'expérience et de niveaux, par différence avec le tour précédent (l'expérience cumulée de l'hôte
    /// couvre les montées de niveau ; une baisse est une pénalité de mort). Un hôte qui ne tient pas le cumul
    /// (`exp_total` à 0) ne compte que les niveaux.
    fn track_progress(&mut self, me: &SelfView) {
        if let Some((level, total)) = self.progress {
            if me.level > level {
                self.stats.level_ups += (me.level - level) as u32;
                self.caution.levelled_up();
            }
            if me.exp_total > total {
                self.stats.exp_gained = self.stats.exp_gained.saturating_add(me.exp_total - total);
            } else if me.exp_total < total && me.level <= level {
                self.stats.exp_lost = self.stats.exp_lost.saturating_add(total - me.exp_total);
            }
        }
        self.progress = Some((me.level, me.exp_total));
    }

    fn enter(&mut self, next: BotState, now: Instant, reason: &'static str) {
        if next != self.state {
            self.state = next;
            self.entered_at = Some(now);
            self.reason = reason;
            self.stats.transitions += 1;
        }
    }

    fn blacklisted(&self) -> Vec<EntityId> {
        self.blacklist.iter().map(|(id, _)| *id).collect()
    }

    fn blacklist(&mut self, id: EntityId, now: Instant) {
        self.blacklist.retain(|(i, _)| *i != id);
        self.blacklist.push((id, now + BLACKLIST_FOR));
    }

    // ---------------------------------------------------------------------------------------------
    // Un tour
    // ---------------------------------------------------------------------------------------------

    /// Décide les actions de ce tour.
    pub fn think(&mut self, p: &Perception, cfg: &BotConfig) -> Vec<Action> {
        let now = p.now;
        let mut out = Vec::new();
        self.blacklist.retain(|(_, until)| *until > now);
        self.track_progress(&p.me);

        if p.me.dead {
            return self.think_dead(p.me.pos, cfg, now);
        }
        if self.state.is_dead() {
            // Ressuscité : tout repart de zéro.
            self.enter(BotState::Idle, now, "revived");
            self.nav.clear();
            self.target = None;
            self.flee_point = None;
            self.resurrect_asked = None;
        }

        // Réglages de ce tour, selon la prudence du bot (un compagnon suit les choix de son maître).
        let caution = self.caution.clone();
        let tuned = if matches!(self.mode, Mode::Autonomous) { caution.tune(cfg) } else { std::borrow::Cow::Borrowed(cfg) };
        let cfg: &BotConfig = &tuned;

        // Chef d'un groupe de bots : la mort d'un membre lui apprend la même chose que la sienne.
        if cfg.learn_from_deaths && matches!(self.mode, Mode::Autonomous) {
            let members = p.me.party.as_ref().map(|pt| pt.members.clone()).unwrap_or_default();
            for o in p.players.iter().filter(|o| members.contains(&o.id) && o.id != p.me.id) {
                let seen = self.mourned.contains(&o.id);
                if o.dead && !seen {
                    self.mourned.push(o.id);
                    self.learn_death(o.pos, now);
                } else if !o.dead && seen {
                    self.mourned.retain(|id| *id != o.id);
                }
            }
        }

        // Trajet en portail demandé : arrivé (le voyage continue vers le portail suivant de l'itinéraire, ou à pied
        // vers le terrain), ou échoué (terrain écarté).
        if let Some((at, r)) = self.portal_sent {
            if p.me.pos.dist2d(r.landing) <= 4000.0 {
                self.portal_sent = None;
                self.stats.portal_trips += 1;
                match r.next_leg() {
                    Some(next) => self.portal = Some(next),
                    None => self.travel = Some(r.ground),
                }
                self.travel_fails = 0;
                self.nav.clear();
            } else if now.saturating_duration_since(at) > PORTAL_WAIT {
                self.portal_sent = None;
                self.refused.push((r.ground, now + REFUSE_GROUND_FOR, 0.0));
            }
        }

        // Parchemin lu : téléporté (le trajet repart d'ici), ou refusé (pas d'autre parchemin avant dix minutes).
        if let Some((at, from)) = self.scroll_sent {
            if p.me.pos.dist2d(from) > 2000.0 {
                self.scroll_sent = None;
                self.stats.scroll_trips += 1;
                self.nav.clear();
                self.travel_fails = 0;
                self.errand_fails = 0;
            } else if now.saturating_duration_since(at) > SCROLL_WAIT {
                self.scroll_sent = None;
                self.next_scroll = Some(now + SCROLL_RETRY);
            }
        }

        let abandon = self.track_quests(p, cfg);

        let threat = targeting::assess(&p.me, &p.monsters);
        self.pulse.observe(&p.me, &p.monsters, now);

        // Quête qui n'avance pas : abandonnée, au calme.
        if let (Some(id), 0) = (abandon, threat.count) {
            self.quest_skip.push((id, now + QUEST_SKIP_ABANDONED));
            self.quest_seen.retain(|(q, ..)| *q != id);
            self.stats.quests_abandoned += 1;
            out.push(Action::AbandonQuest(id));
        }

        // Fuite.
        if self.state == BotState::Fleeing {
            self.think_flee(p, cfg, &threat, &mut out);
            return out;
        }
        // Combat qui se perd au rythme mesuré : la fuite part tout de suite (seuil de fuite à 0 : jamais).
        let losing = cfg.learn_from_deaths && cfg.flee_hp_pct > 0.0 && !p.me.invincible && threat.count > 0 && survival::outmatched(&p.me, &threat) && self.pulse.losing(&p.me, now);
        if losing || survival::should_flee(&p.me, &threat, cfg) {
            self.enter(BotState::Fleeing, now, if p.me.ammo == Some(0) { "no ammo" } else if losing { "losing" } else { "low hp" });
            self.stats.flees += 1;
            // Fuites répétées d'un terrain trop dur : retenues comme une mort. En route vers ailleurs, ou sans munition,
            // ce n'est pas le terrain qui est en cause.
            let hunting = matches!(self.mode, Mode::Autonomous) && self.travel.is_none() && self.portal.is_none() && self.errand.is_none() && p.me.ammo != Some(0);
            if cfg.learn_from_deaths && hunting && self.caution.fled(p.me.pos, now) {
                self.stats.grounds_left += 1;
                self.leave_avoided(now);
                self.dry = RELOCATE_AFTER;
            }
            self.target = None;
            self.nav.clear();
            self.flee_point = None;
            self.flee_clear_since = None;
            out.push(Action::StopAttack);
            self.think_flee(p, cfg, &threat, &mut out);
            return out;
        }

        // Potions : en combat, ou mana à tout moment.
        if let Some(kind) = survival::potion_wanted(&p.me, cfg, self.last_potion, now) {
            if p.me.in_combat || threat.count > 0 || kind == PotionKind::Mp {
                out.push(Action::Potion(kind));
                self.last_potion = Some(now);
            }
        }

        // Cible tuée depuis le tour précédent : comptée tout de suite (le bot peut enchaîner sur une autre).
        let killed = self.target.and_then(|t| p.monster(t)).is_some_and(|m| !m.alive);
        if killed {
            self.stats.kills += 1;
            self.caution.killed();
            // Un terrain de chasse : l'exploration se recentre ici.
            self.camp = Some(p.me.pos);
            self.explore_scale = 1.0;
            self.dry = 0;
            self.target = None;
        }

        // Potions presque épuisées ou sac plein : course chez le marchand (plus de nouvelle proie en route).
        if threat.count == 0 && self.target.is_none() && !p.me.in_combat {
            if let Some((m, kind)) = self.wants_errand(p, cfg) {
                self.errand = Some(m);
                self.errand_kind = kind;
                self.errand_since = Some(now);
                self.errand_fails = 0;
                self.nav.clear();
                self.idle_until = None;
            }
        }

        // Butin à portée, sans agresseur : ramassé avant d'engager un nouveau monstre.
        let loot_first = threat.count == 0 && cfg.allow_loot && p.me.free_slots > 0 && self.loot_blocked_until.is_none_or(|t| now >= t) && p.items.iter().any(|i| i.mine);

        // Récolte en cours ou cadavre à récolter pour une quête, sans agresseur : avant d'engager un nouveau monstre (le
        // cadavre disparaît vite).
        let harvest_first = threat.count == 0
            && cfg.quests
            && matches!(self.mode, Mode::Autonomous)
            && (self.harvest.is_some() || p.corpse.is_some_and(|c| !self.harvest_tried.iter().any(|(id, until)| *id == c.id && now < *until)));

        // Combat.
        if let Some(t) = if loot_first || harvest_first { None } else { self.choose_target(p, cfg, &threat) } {
            if self.state != BotState::Combat {
                self.enter(BotState::Combat, now, if threat.count > 0 { "attacked" } else { "target" });
                self.nav.clear();
                self.loot_since = None;
            }
            self.combat_tick(p, cfg, t, &mut out);
            return out;
        }
        if self.state == BotState::Combat {
            self.target = None;
            self.attack_order = false;
            self.enter(BotState::Idle, now, if killed { "kill" } else { "target lost" });
        }
        if p.me.attacking.is_some() && !self.state.is_dead() {
            // Attaque qui traîne sans cible décidée (cible devenue inattaquable) : on l'arrête.
            out.push(Action::StopAttack);
        }

        // Butin.
        if cfg.allow_loot && p.me.free_slots > 0 && self.loot_blocked_until.is_none_or(|t| now >= t) {
            if let Some(item) = p.items.iter().filter(|i| i.mine).min_by(|a, b| p.me.pos.dist2d(a.pos).total_cmp(&p.me.pos.dist2d(b.pos))) {
                if self.state != BotState::Looting {
                    self.enter(BotState::Looting, now, "loot");
                    self.loot_since = Some(now);
                    self.nav.clear();
                }
                if self.loot_since.is_some_and(|t| now.saturating_duration_since(t) > LOOT_TIMEOUT) {
                    self.loot_blocked_until = Some(now + LOOT_BACKOFF);
                    self.enter(BotState::Idle, now, "loot timeout");
                    return out;
                }
                let d = p.me.pos.dist2d(item.pos);
                if d <= cfg.pickup_radius {
                    if p.me.moving() {
                        out.push(Action::Stop);
                    }
                    out.push(Action::PickUp(item.id));
                    self.stats.loots += 1;
                } else {
                    let spot = p.me.pos.at_distance_from(item.pos, cfg.pickup_radius * 0.5);
                    if p.me.dest.is_none_or(|dst| dst.dist2d(spot) > ARRIVAL_TOLERANCE) {
                        out.push(Action::MoveTo(spot));
                    }
                }
                return out;
            }
        }
        if self.state == BotState::Looting {
            self.enter(BotState::Idle, now, "loot done");
        }

        // Récolte d'un cadavre pour une quête, à l'écart du combat : lancement, barre du client, récolte.
        if self.harvest_tick(p, cfg, &mut out) {
            return out;
        }
        // Fabrication de l'objet d'une quête, tout en main, sans agresseur.
        if cfg.quests && matches!(self.mode, Mode::Autonomous) && threat.count == 0 && self.next_craft.is_none_or(|t| now >= t) {
            if let Some(q) = p.quests.iter().find(|q| q.craft && !q.done) {
                out.push(Action::CraftForQuest(q.id));
                self.stats.crafts += 1;
                self.next_craft = Some(now + CRAFT_EVERY);
                return out;
            }
        }

        // Progression, à l'écart du combat.
        if cfg.allow_progression && !p.me.in_combat {
            if self.last_equip.is_none_or(|t| now.saturating_duration_since(t) >= EQUIP_EVERY) {
                self.last_equip = Some(now);
                out.push(Action::EquipUpgrades);
            }
            if p.me.skill_points > 0 && self.last_learn.is_none_or(|t| now.saturating_duration_since(t) >= LEARN_EVERY) {
                self.last_learn = Some(now);
                out.push(Action::LearnSkills);
            }
        }

        // Soins et renforcements, au calme.
        let resting = self.state == BotState::Recovering;
        let master_far = match (&self.mode, &p.master) {
            (Mode::Companion(c), Some(m)) => p.me.pos.dist2d(m.pos) > c.follow_distance * 2.0,
            _ => false,
        };
        if threat.count == 0 {
            if p.me.casting && self.support_tries.iter().any(|t| t.2 > now) {
                // Incantation de soutien en cours : un déplacement l'interromprait.
                return out;
            }
            if let Some(a) = self.support(p, cfg, true, cfg.buffs, !master_far) {
                if resting {
                    self.enter(BotState::Idle, now, "support");
                    out.push(Action::Rest(false));
                }
                out.extend(a);
                return out;
            }
        }

        // Repos.
        if survival::should_rest(&p.me, cfg, resting) && threat.count == 0 && !master_far {
            if !resting {
                self.enter(BotState::Recovering, now, "rest");
                self.nav.clear();
                if p.me.moving() {
                    out.push(Action::Stop);
                }
                out.push(Action::Rest(true));
            }
            return out;
        }
        if resting {
            self.enter(BotState::Idle, now, "rested");
            out.push(Action::Rest(false));
        }

        // Comportement du mode.
        match &self.mode {
            Mode::Companion(_) => self.companion_tick(p, cfg, &mut out),
            Mode::Autonomous => self.explore_tick(p, cfg, &mut out),
        }
        out
    }

    /// Ce qu'une mort en `pos` (la sienne, ou celle d'un membre du groupe qu'il mène) change à ses projets : le terrain et
    /// le voyage en cours sont oubliés s'ils mènent là, et un autre terrain est cherché tout de suite.
    fn learn_death(&mut self, pos: Pos, now: Instant) {
        self.caution.died(pos, now);
        if !matches!(self.mode, Mode::Autonomous) {
            return;
        }
        self.leave_avoided(now);
        // Mort en route : cette destination est écartée aussi.
        if let Some(t) = self.travel.take().or(self.portal.take().map(|r| r.ground)) {
            self.refused.push((t, now + REFUSE_GROUND_FOR, 0.0));
            self.dry = RELOCATE_AFTER;
        }
    }

    /// Son terrain de chasse est devenu un lieu à éviter : il en cherche un autre.
    fn leave_avoided(&mut self, now: Instant) {
        if self.camp.is_some_and(|c| self.caution.avoids(c, now)) {
            self.camp = None;
            self.dry = RELOCATE_AFTER;
        }
    }

    fn think_dead(&mut self, pos: Pos, cfg: &BotConfig, now: Instant) -> Vec<Action> {
        if !self.state.is_dead() {
            self.enter(BotState::Dead, now, "died");
            self.died_at = Some(now);
            self.stats.deaths += 1;
            self.pulse.clear();
            if cfg.learn_from_deaths {
                self.learn_death(pos, now);
            }
            self.target = None;
            self.attack_order = false;
            self.nav.clear();
            self.flee_point = None;
            return Vec::new();
        }
        if self.state == BotState::Dead && self.died_at.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(cfg.resurrect_delay_secs)) {
            self.enter(BotState::Resurrecting, now, "resurrect");
        }
        if self.state == BotState::Resurrecting && self.resurrect_asked.is_none_or(|t| now.saturating_duration_since(t) >= RESURRECT_RETRY) {
            self.resurrect_asked = Some(now);
            return vec![Action::Resurrect];
        }
        Vec::new()
    }

    fn think_flee(&mut self, p: &Perception, cfg: &BotConfig, threat: &targeting::Threat, out: &mut Vec<Action>) {
        let now = p.now;
        if let Some(kind) = survival::potion_wanted(&p.me, cfg, self.last_potion, now) {
            out.push(Action::Potion(kind));
            self.last_potion = Some(now);
        }
        if threat.count == 0 {
            let since = *self.flee_clear_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= FLEE_CLEAR_AFTER {
                self.flee_point = None;
                self.nav.clear();
                if p.me.moving() {
                    out.push(Action::Stop);
                }
                self.enter(BotState::Recovering, now, "escaped");
                out.push(Action::Rest(true));
                return;
            }
        } else {
            self.flee_clear_since = None;
            // Remis d'aplomb par ses potions : il fait face aux poursuivants (un archer sans munition continue de fuir).
            if cfg.learn_from_deaths && p.me.ammo != Some(0) && p.me.hp_ratio() * 100.0 >= cfg.rest_until_pct {
                self.flee_point = None;
                self.nav.clear();
                self.enter(BotState::Idle, now, "turned back");
                return;
            }
        }
        let threats: Vec<&MonsterView> = p.monsters.iter().filter(|m| m.alive && m.aggro_me).collect();
        // Archer sans munition : il fuit vers le marchand qui en vend (s'il est connu), où il ira de toute façon.
        let to_shop = p.merchant.filter(|m| p.me.ammo == Some(0) && m.ammo_price.is_some()).and_then(|m| self.travel_leg(p, m.pos));
        let mut fp = to_shop.or(self.flee_point).unwrap_or_else(|| survival::flee_point(&p.me, &threats, p.terrain));
        if p.me.pos.dist2d(fp) < ARRIVAL_TOLERANCE {
            fp = survival::flee_point(&p.me, &threats, p.terrain);
        }
        self.flee_point = Some(fp);
        if p.me.dest.is_none_or(|d| d.dist2d(fp) > ARRIVAL_TOLERANCE) {
            out.push(Action::MoveTo(fp));
        }
    }

    /// Cible de ce tour : la cible courante si elle vaut encore, sinon selon les menaces et le mode.
    fn choose_target(&mut self, p: &Perception, cfg: &BotConfig, threat: &targeting::Threat) -> Option<EntityId> {
        if !cfg.allow_combat {
            return None;
        }
        let now = p.now;
        let bl = self.blacklisted();
        let me = &p.me;
        if let Some(t) = self.target {
            if let Some(m) = p.monster(t) {
                let riposte_elsewhere = threat.count > 0 && !m.aggro_me;
                // Compagnon passif : il ne garde une cible que si elle le frappe ou sur ordre.
                let passive_drop = matches!(&self.mode, Mode::Companion(c) if c.stance == Stance::Passive) && !m.aggro_me && !self.attack_order;
                if m.alive && m.attackable && !bl.contains(&t) && !riposte_elsewhere && !passive_drop && me.pos.dist2d(m.pos) <= cfg.scan_radius * 1.5 {
                    // Cible qui ne perd pas de PV depuis trop longtemps (inaccessible ?) : écartée.
                    if m.hp != self.target_hp.0 {
                        self.target_hp = (m.hp, Some(now));
                    } else if self.target_hp.1.is_some_and(|t0| now.saturating_duration_since(t0) > TARGET_TIMEOUT) {
                        self.blacklist(t, now);
                        self.stats.stuck += 1;
                        self.target = None;
                        return None;
                    }
                    return Some(t);
                }
            }
            self.target = None;
        }
        let pick = if threat.count > 0 {
            targeting::most_threatening(me, &p.monsters, &bl)
        } else {
            match &self.mode {
                Mode::Autonomous => {
                    let fit = me.hp_ratio() * 100.0 >= cfg.engage_hp_pct && self.state != BotState::Recovering && self.errand.is_none() && me.ammo != Some(0);
                    // Tank d'un groupe : d'abord le monstre qui s'en prend à un membre.
                    let protect = if self.role == Some(party::Role::Tank) && me.ammo != Some(0) { targeting::pick_protect(me, &p.monsters, &bl) } else { None };
                    if protect.is_some() {
                        protect
                    } else if fit {
                        targeting::pick_autonomous(me, &p.monsters, cfg, &bl)
                    } else {
                        None
                    }
                }
                // Soigneur de groupe : il ne se bat que contre ce qui l'attaque (ci-dessus) et garde son mana.
                Mode::Companion(_) if self.role == Some(party::Role::Support) => None,
                // Dégâts derrière un tank : la cible du chef une fois qu'il l'a engagée.
                Mode::Companion(c) if self.role == Some(party::Role::Damage) && self.leader_tank && c.stance == Stance::Defensive => targeting::pick_after_tank(p.master.as_ref(), &p.monsters, &bl),
                Mode::Companion(c) => {
                    let master = p.master.as_ref();
                    match c.stance {
                        Stance::Passive if self.attack_order => targeting::pick_defensive(master, &p.monsters, &bl),
                        Stance::Passive => None,
                        Stance::Defensive => targeting::pick_defensive(master, &p.monsters, &bl),
                        Stance::Aggressive => targeting::pick_aggressive(me, master, &p.monsters, cfg, &bl, AGGRESSIVE_LEASH),
                    }
                }
            }
        };
        if let Some(t) = pick {
            self.camp_empty = false;
            self.target = Some(t);
            self.target_hp = (p.monster(t).map(|m| m.hp).unwrap_or(0), Some(now));
        }
        pick
    }

    fn combat_tick(&mut self, p: &Perception, cfg: &BotConfig, t: EntityId, out: &mut Vec<Action>) {
        let me = &p.me;
        let Some(m) = p.monster(t) else { return };
        let dist = me.pos.dist2d(m.pos);
        if !me.casting {
            // Soin (soi ou un allié à portée), sinon attaque, sinon renforcement s'il reste de quoi combattre.
            if let Some(a) = self.support(p, cfg, true, false, false) {
                out.extend(a);
            } else if let Some(s) = classes::pick_offensive_skill(me, &p.skills, dist).filter(|_| self.role != Some(party::Role::Support) || me.mp_ratio() > 0.5) {
                // (Un soigneur de groupe garde la moitié de son mana pour les soins.)
                out.push(Action::Cast { skill: s.id, target: t });
            } else if let Some(a) = self.support(p, cfg, false, cfg.buffs && me.mp_ratio() > 0.5, false) {
                out.extend(a);
            }
        }
        let reach = classes::engagement_distance(me.class, me.attack_range) + m.hit_range;
        let keeps_distance = classes::profile(me.class).keeps_distance;
        if keeps_distance && dist > reach + REACH_MARGIN {
            // Classe à distance : se placer au bout de sa portée plutôt que de laisser le serveur l'amener au contact.
            let spot = me.pos.at_distance_from(m.pos, reach * 0.85);
            if me.dest.is_none_or(|d| d.dist2d(spot) > 100.0) {
                out.push(Action::MoveTo(spot));
            }
            return;
        }
        if me.attacking != Some(t) {
            out.push(Action::Attack(t));
        }
    }

    fn companion_tick(&mut self, p: &Perception, cfg: &BotConfig, out: &mut Vec<Action>) {
        let now = p.now;
        if self.errand.is_some() {
            self.companion_errand_tick(p, cfg, out);
            return;
        }
        let Mode::Companion(c) = &self.mode else { return };
        let Some(master) = &p.master else {
            // Maître hors de vue : on attend.
            if self.state != BotState::Idle {
                self.enter(BotState::Idle, now, "master away");
            }
            return;
        };
        match c.order {
            Order::Stay(spot) => {
                if p.me.pos.dist2d(spot) > ARRIVAL_TOLERANCE * 2.0 {
                    if p.me.dest.is_none_or(|d| d.dist2d(spot) > ARRIVAL_TOLERANCE) {
                        out.push(Action::MoveTo(spot));
                    }
                } else if self.state != BotState::Idle {
                    self.enter(BotState::Idle, now, "staying");
                }
            }
            Order::Follow => {
                let d = p.me.pos.dist2d(master.pos);
                let (follow_distance, slot) = (c.follow_distance, c.slot);
                if d > follow_distance * 1.5 {
                    if self.state != BotState::Following {
                        self.enter(BotState::Following, now, "follow");
                    }
                    let want = party::follow_point(master.pos, p.me.pos, follow_distance, slot.0, slot.1);
                    if p.me.dest.is_none_or(|dst| dst.dist2d(want) > follow_distance * 0.5) {
                        out.push(Action::MoveTo(want));
                    }
                } else if d <= follow_distance && self.state == BotState::Following {
                    self.enter(BotState::Idle, now, "near master");
                    if p.me.moving() {
                        out.push(Action::Stop);
                    }
                }
            }
        }
    }

    /// Course d'un compagnon en cours : marche jusqu'à la boutique, achat ou réparation, puis il retourne suivre son
    /// maître. Abandonnée si le maître s'éloigne de la boutique, disparaît, ou au bout de `COMPANION_ERRAND_TIMEOUT`.
    fn companion_errand_tick(&mut self, p: &Perception, cfg: &BotConfig, out: &mut Vec<Action>) {
        let now = p.now;
        let Some(at) = self.errand else { return };
        let master_left = p.master.as_ref().is_none_or(|m| m.dead || m.pos.dist2d(at) > COMPANION_SHOP_RANGE * 1.5);
        if master_left || self.errand_since.is_some_and(|t| now.saturating_duration_since(t) > COMPANION_ERRAND_TIMEOUT) {
            self.abandon_errand(now);
            self.nav.clear();
            self.enter(BotState::Idle, now, "errand dropped");
            return;
        }
        let kind = self.errand_kind;
        if p.me.pos.dist2d(at) <= SHOP_REACH {
            if p.me.moving() {
                out.push(Action::Stop);
            }
            match kind {
                Errand::Shop => {
                    out.push(shop_order(p, cfg));
                    self.stats.shop_visits += 1;
                }
                Errand::Repair => {
                    out.push(Action::Repair);
                    self.stats.repairs += 1;
                }
                Errand::Gear => {
                    // Achat, puis les pièces achetées portées tout de suite.
                    out.push(Action::BuyGear);
                    out.push(Action::EquipUpgrades);
                    self.stats.gear_visits += 1;
                }
                _ => {}
            }
            self.end_errand(now);
            self.nav.clear();
            let done = match kind {
                Errand::Repair => "repaired",
                Errand::Gear => "gear bought",
                _ => "shopped",
            };
            self.enter(BotState::Idle, now, done);
            return;
        }
        if self.state != BotState::Exploring || self.nav.goal().is_none_or(|g| g.dist2d(at) > ARRIVAL_TOLERANCE) {
            if !self.nav.set_goal(p.terrain, p.me.pos, at, now) {
                self.route_failed(now);
                return;
            }
            self.enter(BotState::Exploring, now, kind.reason());
        }
        match self.nav.step(p.terrain, p.me.pos, p.me.dest, now) {
            NavStep::Move(wp) => out.push(Action::MoveTo(wp)),
            NavStep::Continue => {}
            // Au bout du chemin sans être à portée de la boutique : un nouveau chemin au tour suivant.
            NavStep::Arrived | NavStep::Idle => self.nav.clear(),
            NavStep::Stuck => {
                self.stats.stuck += 1;
                if !self.nav.replan(p.terrain, p.me.pos, now) {
                    out.push(Action::Stop);
                    self.nav.clear();
                    self.route_failed(now);
                }
            }
        }
    }

    fn explore_tick(&mut self, p: &Perception, cfg: &BotConfig, out: &mut Vec<Action>) {
        let now = p.now;
        if let Some(m) = self.errand {
            if p.me.pos.dist2d(m) <= SHOP_REACH {
                if p.me.moving() {
                    out.push(Action::Stop);
                }
                let kind = self.errand_kind;
                match kind {
                    Errand::Shop => {
                        out.push(shop_order(p, cfg));
                        self.stats.shop_visits += 1;
                    }
                    Errand::Repair => {
                        out.push(Action::Repair);
                        self.stats.repairs += 1;
                    }
                    Errand::Gear => {
                        // Achat, puis les pièces achetées portées tout de suite.
                        out.push(Action::BuyGear);
                        out.push(Action::EquipUpgrades);
                        self.stats.gear_visits += 1;
                    }
                    Errand::TakeQuest(id) => {
                        out.push(Action::AcceptQuest(id));
                        // Prise ou non, la même offre n'est pas relancée tout de suite.
                        self.quest_skip.push((id, now + QUEST_SKIP));
                    }
                    Errand::TurnIn(id) => {
                        out.push(Action::CompleteQuest(id));
                        self.quest_skip.push((id, now + QUEST_SKIP));
                    }
                    Errand::Buy(id) => {
                        out.push(Action::BuyForQuest(id));
                        self.stats.quest_purchases += 1;
                        // Réussi, la quête est remplie et l'achat ne revient pas ; manqué, il attend dix minutes.
                        self.gather_skip.push((id, now + QUEST_SKIP));
                    }
                    Errand::Prep(id) => {
                        out.push(Action::PrepareHarvest(id));
                        self.stats.harvest_preps += 1;
                        // Réussi, l'étape ne revient pas (la suivante, ailleurs, reste permise) ; manqué, ce lieu
                        // attend dix minutes.
                        self.prep_tried.push((m, now + QUEST_SKIP));
                    }
                    Errand::Gather(id) => {
                        out.push(Action::GatherQuest(id));
                        self.stats.quest_gathers += 1;
                        self.gather_tries.retain(|(_, t)| now.saturating_duration_since(*t) < QUEST_SKIP);
                        self.gather_tries.push((id, now));
                        // Trop de ramassages sans voir la quête remplie : l'objet est laissé de côté un moment.
                        if self.gather_tries.iter().filter(|(q, _)| *q == id).count() >= GATHER_TRIES {
                            self.gather_skip.push((id, now + QUEST_SKIP));
                            self.gather_tries.retain(|(q, _)| *q != id);
                        }
                        self.end_errand(now);
                        self.nav.clear();
                        self.idle_until = Some(now + GATHER_TIME);
                        self.enter(BotState::Idle, now, "gathered");
                        return;
                    }
                }
                self.end_errand(now);
                // Retour au terrain de chasse s'il est loin d'ici.
                if let Some(c) = self.camp {
                    if self.travel.is_none() && c.dist2d(p.me.pos) > cfg.explore_radius.max(1500.0) {
                        self.travel = Some(c);
                        self.travel_fails = 0;
                    }
                }
                self.nav.clear();
                self.idle_until = Some(now + Duration::from_secs(3));
                self.enter(BotState::Idle, now, match kind {
                    Errand::Shop => "shopped",
                    Errand::Repair => "repaired",
                    Errand::Gear => "gear bought",
                    Errand::TakeQuest(_) => "quest taken",
                    Errand::TurnIn(_) => "quest returned",
                    Errand::Gather(_) => "gathered",
                    Errand::Buy(_) => "quest item bought",
                    Errand::Prep(_) => "harvest prepared",
                });
                return;
            }
            if self.errand_since.is_some_and(|t| now.saturating_duration_since(t) > ERRAND_TIMEOUT) {
                self.abandon_errand(now);
            }
        }
        // Parchemin de voyage : lu au calme, puis le bot attend la téléportation sur place.
        if self.scroll_sent.is_some() {
            return;
        }
        if let Some(a) = self.scroll_wanted(p, cfg) {
            if p.me.moving() {
                out.push(Action::Stop);
            }
            out.push(a);
            self.scroll_sent = Some((now, p.me.pos));
            self.nav.clear();
            return;
        }
        // Au portail de départ, hors combat (le serveur refuse un joueur en combat) : le trajet.
        if let Some(r) = self.portal.filter(|r| self.errand.is_none() && p.me.pos.dist2d(r.depart) <= PORTAL_REACH) {
            if !p.me.in_combat {
                if p.me.moving() {
                    out.push(Action::Stop);
                }
                out.push(Action::UsePortal { route: r.id });
                self.portal = None;
                self.portal_sent = Some((now, r));
                self.nav.clear();
                self.idle_until = Some(now + Duration::from_secs(3));
                self.enter(BotState::Idle, now, "portal");
            }
            return;
        }
        if self.state == BotState::Exploring {
            match self.nav.step(p.terrain, p.me.pos, p.me.dest, now) {
                NavStep::Move(wp) => out.push(Action::MoveTo(wp)),
                NavStep::Continue => {}
                NavStep::Arrived | NavStep::Idle => {
                    self.stats.explorations += 1;
                    // Rien à chasser par ici : la prochaine exploration ira plus loin.
                    let bl = self.blacklisted();
                    let prey_here = p.monsters.iter().any(|m| targeting::eligible(&p.me, m, cfg, &bl));
                    if prey_here {
                        self.camp_empty = false;
                        self.explore_scale = 1.0;
                        self.dry = 0;
                    } else {
                        self.dry += 1;
                        if self.camp.is_none() {
                            self.explore_scale = (self.explore_scale * 1.5).min(MAX_EXPLORE_SCALE);
                        }
                    }
                    self.idle_until = Some(now + Duration::from_millis(self.rng.gen_range(2000..8000)));
                    self.enter(BotState::Idle, now, "arrived");
                }
                NavStep::Stuck => {
                    self.stats.stuck += 1;
                    if self.nav.replan(p.terrain, p.me.pos, now) {
                        if let NavStep::Move(wp) = self.nav.step(p.terrain, p.me.pos, None, now) {
                            out.push(Action::MoveTo(wp));
                        }
                    } else {
                        out.push(Action::Stop);
                        self.route_failed(now);
                        self.idle_until = Some(now + Duration::from_secs(3));
                        self.enter(BotState::Idle, now, "stuck");
                    }
                }
            }
            return;
        }
        if cfg.explore_radius <= 0.0 || self.idle_until.is_some_and(|t| now < t) {
            if self.state != BotState::Idle {
                self.enter(BotState::Idle, now, "waiting");
            }
            return;
        }
        // Debout sur du sol bloqué, ou sans chemin depuis une poche fermée : la sortie la plus proche, en ligne droite.
        if (self.no_route || p.terrain.is_blocked(p.me.pos.x as f64, p.me.pos.z as f64)) && self.way_out_at.is_none_or(|t| now.saturating_duration_since(t) >= WAY_OUT_EVERY) {
            self.way_out_at = Some(now);
            self.no_route = false;
            if let Some(out_at) = pathfinding::way_out(p.terrain, p.me.pos) {
                self.stats.ways_out += 1;
                // Un terrain de chasse enfermé ne vaut rien.
                self.camp = None;
                self.nav.set_straight(p.me.pos, out_at, now);
                self.enter(BotState::Exploring, now, "way out");
                out.push(Action::MoveTo(out_at));
                return;
            }
        }
        if let Some(goal) = self.pick_explore_goal(p, cfg) {
            if self.nav.set_goal(p.terrain, p.me.pos, goal, now) {
                self.enter(BotState::Exploring, now, if self.errand.is_some() { self.errand_kind.reason() } else if self.travel.is_some() { "travel" } else { "explore" });
                if let NavStep::Move(wp) = self.nav.step(p.terrain, p.me.pos, p.me.dest, now) {
                    out.push(Action::MoveTo(wp));
                }
                return;
            }
            self.route_failed(now);
        }
        self.idle_until = Some(now + Duration::from_secs(5));
        if self.state != BotState::Idle {
            self.enter(BotState::Idle, now, "no goal");
        }
    }

    /// Point d'exploration : dans le disque d'exploration autour du terrain de chasse (sinon du point d'ancrage,
    /// avec le facteur d'éloignement), hors sol bloqué, à plus de 500 unités d'ici ; huit tirages au plus.
    fn pick_explore_goal(&mut self, p: &Perception, cfg: &BotConfig) -> Option<Pos> {
        // Bot déplacé très loin de son centre d'exploration (téléporté par un MJ, portail, résurrection ailleurs) :
        // un but tiré autour d'un centre à des dizaines de milliers d'unités n'aurait pas de chemin et le bot
        // resterait inactif. Il chasse alors là où il est.
        // Course chez le marchand : étape suivante (l'arrivée est traitée par `explore_tick`).
        if let Some(m) = self.errand {
            let leg = self.next_leg(p, cfg, m);
            if leg.is_none() {
                self.route_failed(p.now);
            }
            return leg;
        }
        // Marche vers le portail de départ d'un itinéraire (son usage est traité par `explore_tick`).
        if let Some(r) = self.portal {
            let leg = self.next_leg(p, cfg, r.depart);
            if leg.is_none() {
                self.route_failed(p.now);
            }
            return leg;
        }
        // Voyage vers un terrain de chasse : étape suivante, ou arrivée (le terrain devient le centre de chasse).
        if let Some(t) = self.travel {
            if t.dist2d(p.me.pos) <= cfg.explore_radius.max(1500.0) {
                self.camp = Some(t);
                self.camp_empty = true;
                self.explore_scale = 1.0;
                self.travel = None;
                self.travel_fails = 0;
                self.dry = 0;
            } else {
                let leg = self.next_leg(p, cfg, t);
                if leg.is_none() {
                    self.route_failed(p.now);
                }
                return leg;
            }
        } else if let Some(a) = self.quest_area(p, cfg) {
            // Ce qu'une quête demande se chasse ailleurs : le bot s'y rend.
            self.travel = Some(a);
            self.travel_fails = 0;
            self.dry = 0;
            self.stats.relocations += 1;
            return self.next_leg(p, cfg, a);
        } else if cfg.hunting_grounds && self.dry >= RELOCATE_AFTER {
            // Terrain proposé où rien ne s'est montré : écarté un moment, sinon deux terrains vides se renverraient le bot
            // sans fin.
            if let Some(c) = self.camp.filter(|_| std::mem::take(&mut self.camp_empty)) {
                self.refused.push((c, p.now + REFUSE_GROUND_FOR, 0.0));
                self.stats.empty_grounds += 1;
            }
            // Plus de proie à sa mesure ici (village sûr, bot qui a monté de niveau) : un terrain de son niveau.
            match self.choose_ground(p, cfg) {
                Some(Route::Walk(g)) => {
                    self.travel = Some(g);
                    self.travel_fails = 0;
                    self.dry = 0;
                    self.stats.relocations += 1;
                    return self.next_leg(p, cfg, g);
                }
                Some(Route::Portal(r)) => {
                    self.portal = Some(r);
                    self.travel_fails = 0;
                    self.dry = 0;
                    self.stats.relocations += 1;
                    return self.next_leg(p, cfg, r.depart);
                }
                None => {}
            }
        }
        let center = self.camp.unwrap_or(p.me.home);
        if center.dist2d(p.me.pos) > cfg.explore_radius * MAX_EXPLORE_SCALE * 2.0 {
            self.camp = Some(p.me.pos);
            self.explore_scale = 1.0;
        }
        let (home, scale) = match self.camp {
            Some(c) => (c, 1.0),
            None => (p.me.home, self.explore_scale),
        };
        for _ in 0..8 {
            let angle = self.rng.gen_range(0.0..std::f64::consts::TAU);
            let r = cfg.explore_radius * scale * self.rng.gen_range(0.0f64..1.0).sqrt();
            let x = home.x as f64 + r * angle.cos();
            let z = home.z as f64 + r * angle.sin();
            let goal = Pos::new(x as f32, p.terrain.height(x, z).unwrap_or(p.me.pos.y), z as f32);
            if !p.terrain.is_blocked(x, z) && goal.dist2d(p.me.pos) > 500.0 {
                return Some(goal);
            }
        }
        None
    }

    /// Premier terrain de chasse proposé par l'hôte qui n'est ni ici (au-delà du rayon d'exploration), ni trop loin,
    /// ni écarté récemment ; ou un itinéraire par portail vers un terrain de son niveau, si la marche seule est
    /// impossible ou au moins `PORTAL_GAIN` fois plus longue.
    fn choose_ground(&mut self, p: &Perception, cfg: &BotConfig) -> Option<Route> {
        let now = p.now;
        self.refused.retain(|(_, until, _)| now < *until);
        let here = cfg.explore_radius.max(1500.0);
        // L'hôte ne propose au-delà de `MaxTravelUnits` que si rien ne convient plus près.
        let reach = cfg.max_travel_units * FAR_TRAVEL;
        let refused = |g: Pos| self.refused.iter().any(|(r, _, around)| r.dist2d(g) < here.max(*around)) || cfg.learn_from_deaths && self.caution.avoids(g, now);
        let walk = p.hunting_grounds
            .iter()
            .copied()
            .filter(|g| {
                let d = g.dist2d(p.me.pos);
                d > here && d <= reach
            })
            .find(|g| !refused(*g));
        // Par un ou plusieurs portails : le plus court payable (30 % de marge pour la taxe des régions) ; pris si la
        // marche seule est impossible ou bien plus longue.
        let portal = cfg
            .portals
            .then(|| p.portal_routes.iter().filter(|r| p.me.money >= r.fee + r.fee * 3 / 10 && r.walk(p.me.pos) <= reach && r.ground.dist2d(p.me.pos) > here && !refused(r.ground)).min_by(|a, b| a.walk(p.me.pos).total_cmp(&b.walk(p.me.pos))).copied())
            .flatten();
        match (walk, portal) {
            (Some(g), Some(r)) if r.walk(p.me.pos) * PORTAL_GAIN < g.dist2d(p.me.pos) => Some(Route::Portal(r)),
            (Some(g), _) => Some(Route::Walk(g)),
            (None, Some(r)) => Some(Route::Portal(r)),
            (None, None) => None,
        }
    }

    /// Étape suivante d'une longue marche vers `t` : le trajet entier est cherché au départ (et refait si le bot s'en est
    /// éloigné), puis suivi étape par étape ; sans trajet connu, au plus droit (`travel_leg`) si elle est à moins de
    /// `BLIND_TRAVEL`, sinon `None`.
    fn next_leg(&mut self, p: &Perception, cfg: &BotConfig, t: Pos) -> Option<Pos> {
        let here = p.me.pos;
        if here.dist2d(t) <= TRAVEL_LEG {
            return self.travel_leg(p, t);
        }
        let astray = |s: &Pos| s.dist2d(here) > TRAVEL_LEG * 1.5 && !pathfinding::line_clear(p.terrain, here, *s);
        if self.route.as_ref().is_none_or(|(to, steps)| to.dist2d(t) > 1.0 || steps.front().is_some_and(astray)) {
            let steps = pathfinding::route(p.terrain, here, t, p.me.level, cfg.target_level_above);
            if steps.is_none() && here.dist2d(t) > BLIND_TRAVEL {
                self.unreachable = true;
                return None;
            }
            self.route = Some((t, steps.unwrap_or_default().into()));
        }
        let (_, steps) = self.route.as_mut()?;
        // Étapes déjà passées : jusqu'à la dernière qui est à portée.
        if let Some(i) = steps.iter().rposition(|s| s.dist2d(here) <= ROUTE_REACH) {
            steps.drain(..=i);
        }
        match steps.front().copied() {
            Some(s) if s.dist2d(here) <= TRAVEL_LEG || !pathfinding::line_clear(p.terrain, here, s) => Some(s),
            // Étape lointaine en vue directe (terrain dégagé) : on s'en approche par bonds.
            Some(s) => self.travel_leg(p, s),
            None => self.travel_leg(p, t),
        }
    }

    /// Étape du voyage vers `t` : un point à `TRAVEL_LEG` au plus dans sa direction (le terrain lui-même s'il est
    /// plus près), hors sol bloqué ; à défaut, des points un peu plus courts ou un peu décalés.
    fn travel_leg(&self, p: &Perception, t: Pos) -> Option<Pos> {
        let (dx, dz) = (t.x as f64 - p.me.pos.x as f64, t.z as f64 - p.me.pos.z as f64);
        let d = dx.hypot(dz);
        if d <= TRAVEL_LEG && !p.terrain.is_blocked(t.x as f64, t.z as f64) {
            return Some(t);
        }
        let base = dz.atan2(dx);
        for k in 0..9 {
            let turn = [0.0, 0.25, -0.25, 0.5, -0.5, 0.0, 0.35, -0.35, 0.0][k];
            let len = TRAVEL_LEG.min(d) * [1.0, 1.0, 1.0, 0.9, 0.9, 0.6, 0.6, 0.6, 0.3][k];
            let (x, z) = (p.me.pos.x as f64 + len * (base + turn).cos(), p.me.pos.z as f64 + len * (base + turn).sin());
            if !p.terrain.is_blocked(x, z) {
                return Some(Pos::new(x as f32, p.terrain.height(x, z).unwrap_or(p.me.pos.y), z as f32));
            }
        }
        None
    }

    /// Course chez le marchand voulue : potions de vie au quart du stock visé ou moins (et de quoi en racheter cinq),
    /// ou sac presque plein d'objets vendables ; bot autonome, marchand connu, pas de course récente.
    /// Alliés à soutenir : membres du groupe et maître d'un compagnon, en vie (`ArchBot.HealAllies`).
    fn allies<'p>(&self, p: &'p Perception, cfg: &BotConfig) -> Vec<Ally<'p>> {
        if !cfg.heal_allies {
            return Vec::new();
        }
        let members = p.me.party.as_ref().map(|pt| pt.members.as_slice()).unwrap_or(&[]);
        let mut out: Vec<Ally> = p
            .players
            .iter()
            .filter(|o| !o.dead && o.id != p.me.id && (members.contains(&o.id) || p.master.as_ref().is_some_and(|m| m.id == o.id)))
            .map(|o| Ally { id: o.id, pos: o.pos, hp_ratio: o.hp_ratio(), effects: &o.effects })
            .collect();
        if let Some(m) = p.master.as_ref().filter(|m| !m.dead && !out.iter().any(|a| a.id == m.id)) {
            out.push(Ally { id: m.id, pos: m.pos, hp_ratio: m.hp_ratio(), effects: &m.effects });
        }
        out
    }

    /// Soin ou purge (`heals`) ou renforcement (`buffs`) à donner : l'incantation (arrêt d'abord, un déplacement
    /// l'interromprait) si la cible est à portée, sinon, avec `approach`, la course jusqu'à elle.
    fn support(&mut self, p: &Perception, cfg: &BotConfig, heals: bool, buffs: bool, approach: bool) -> Option<Vec<Action>> {
        let now = p.now;
        self.support_tries.retain(|t| t.2 > now);
        if p.me.casting || !heals && !buffs {
            return None;
        }
        let allies = self.allies(p, cfg);
        let tries = &self.support_tries;
        let skip = |s: u32, t: EntityId| tries.iter().any(|x| x.0 == s && x.1 == t);
        let ally_below = if self.role == Some(party::Role::Support) { support::HEALER_ALLY_HEAL_BELOW } else { support::ALLY_HEAL_BELOW };
        let plan = heals.then(|| support::pick_heal(&p.me, &allies, &p.skills, ally_below, &skip)).flatten().or_else(|| heals.then(|| support::pick_purge(&p.me, &allies, &p.skills, &skip)).flatten()).or_else(|| buffs.then(|| support::pick_buff(&p.me, &allies, &p.skills, &skip)).flatten())?;
        let d = p.me.pos.dist2d(plan.at);
        if d <= plan.range {
            let cast_ms = p.skills.iter().find(|s| s.id == plan.skill).map(|s| s.cast_ms).unwrap_or(0);
            let retry = if plan.heal { HEAL_RETRY } else { BUFF_RETRY } + Duration::from_millis(cast_ms);
            self.support_tries.push((plan.skill, plan.target, now + retry));
            if plan.heal && plan.target != p.me.id {
                self.stats.ally_heals += 1;
            } else if plan.purge {
                self.stats.purges += 1;
            } else if !plan.heal {
                self.stats.buffs += 1;
            }
            let mut out = Vec::new();
            if p.me.moving() {
                out.push(Action::Stop);
            }
            out.push(Action::Cast { skill: plan.skill, target: plan.target });
            return Some(out);
        }
        if !approach || d > if plan.heal { HEAL_REACH } else { support::BUFF_REACH } {
            return None;
        }
        let spot = p.me.pos.at_distance_from(plan.at, plan.range * 0.7);
        Some(if p.me.dest.is_none_or(|dst| dst.dist2d(spot) > ARRIVAL_TOLERANCE) { vec![Action::MoveTo(spot)] } else { Vec::new() })
    }

    /// Course à faire : réparation d'abord (un objet porté sous `RepairBelowPercent`, de quoi payer, une place dans le
    /// sac pour l'y ranger le temps de la réparation), puis quête à rendre, marchand (potions ou munitions presque
    /// épuisées, sac presque plein), enfin quête à prendre (`ArchBot.Quests`, `MaxQuests`).
    fn wants_errand(&self, p: &Perception, cfg: &BotConfig) -> Option<(Pos, Errand)> {
        if self.errand.is_some() {
            return None;
        }
        if let Mode::Companion(c) = &self.mode {
            return self.companion_errand(p, cfg, c);
        }
        if let Some(r) = self.repair_wanted(p, cfg) {
            return Some((r, Errand::Repair));
        }
        // Équipement meilleur que le sien, payable, chez un marchand à distance de voyage (une place dans le sac).
        if cfg.buy_gear {
            if let Some(at) = self.gear_wanted(p).filter(|at| at.dist2d(p.me.pos) <= cfg.max_travel_units) {
                return Some((at, Errand::Gear));
            }
        }
        let quest_ok = cfg.quests && self.next_quest.is_none_or(|t| p.now >= t);
        let skipped = |id: u32| self.quest_skip.iter().any(|(q, until)| *q == id && p.now < *until);
        // Quête aux objectifs remplis : la rendre, au PNJ le plus proche (une place dans le sac pour la récompense).
        if quest_ok && p.me.free_slots >= 1 {
            if let Some((q, at)) = p
                .quests
                .iter()
                .filter(|q| q.done && !skipped(q.id))
                .filter_map(|q| q.turn_in.map(|at| (q, at)))
                .min_by(|a, b| a.1.dist2d(p.me.pos).total_cmp(&b.1.dist2d(p.me.pos)))
            {
                return Some((at, Errand::TurnIn(q.id)));
            }
        }
        if let Some(m) = self.shop_wanted(p, cfg) {
            return Some((m, Errand::Shop));
        }
        let skip_gather = |id: u32| self.gather_skip.iter().any(|(q, until)| *q == id && p.now < *until);
        // Objet de quête à acheter (le reste rempli), de quoi le payer et une place dans le sac, à distance de voyage.
        if quest_ok && p.me.free_slots >= 1 {
            if let Some((q, b)) = p
                .quests
                .iter()
                .filter(|q| !q.done && !skip_gather(q.id))
                .filter_map(|q| q.purchase.map(|b| (q, b)))
                .filter(|(_, b)| p.me.money >= b.cost && b.at.dist2d(p.me.pos) <= cfg.max_travel_units)
                .min_by(|a, b| a.1.at.dist2d(p.me.pos).total_cmp(&b.1.at.dist2d(p.me.pos)))
            {
                return Some((b.at, Errand::Buy(q.id)));
            }
        }
        // Objet à récolter ou à fabriquer, sans la compétence, la recette ou l'outil : chez qui les obtenir, de quoi
        // payer. (Pas de mise de côté de la quête ici : un achat de matériaux pour elle ne bloque pas sa préparation ;
        // seul le lieu d'une étape manquée attend.)
        if quest_ok && p.me.free_slots >= 1 {
            if let Some((q, b)) = p
                .quests
                .iter()
                .filter(|q| !q.done)
                .filter_map(|q| q.harvest_prep.map(|b| (q, b)))
                .filter(|(_, b)| !self.prep_tried.iter().any(|(at, until)| at.dist2d(b.at) < SHOP_REACH && p.now < *until))
                .filter(|(_, b)| p.me.money >= b.cost && b.at.dist2d(p.me.pos) <= cfg.max_travel_units)
                .min_by(|a, b| a.1.at.dist2d(p.me.pos).total_cmp(&b.1.at.dist2d(p.me.pos)))
            {
                return Some((b.at, Errand::Prep(q.id)));
            }
        }
        // Objet du monde à ramasser pour une quête en cours (une place dans le sac), à distance de voyage.
        if quest_ok && p.me.free_slots >= 1 {
            if let Some((q, at)) = p
                .quests
                .iter()
                .filter(|q| !q.done && !skip_gather(q.id))
                .filter_map(|q| q.gather.map(|g| (q, g)))
                .filter(|(_, g)| g.dist2d(p.me.pos) <= cfg.max_travel_units)
                .min_by(|a, b| a.1.dist2d(p.me.pos).total_cmp(&b.1.dist2d(p.me.pos)))
            {
                return Some((at, Errand::Gather(q.id)));
            }
        }
        // Une quête de plus, si le journal du bot en a la place.
        // (Une place dans le sac : certaines quêtes remettent un objet à porter.)
        if quest_ok && (p.quests.len() as u32) < cfg.max_quests && p.me.free_slots >= 1 {
            // (Une offre déjà prise, que l'hôte n'a pas encore refaite, n'est pas reprise.)
            if let Some(o) = p.quest_offer.filter(|o| !skipped(o.id) && !p.quests.iter().any(|q| q.id == o.id)) {
                return Some((o.giver, Errand::TakeQuest(o.id)));
            }
        }
        None
    }

    /// Suivi des quêtes en cours : nouvelles quêtes comptées comme prises, quêtes disparues après avoir été remplies
    /// comptées comme rendues. Rend une quête à abandonner (en cours depuis `QUEST_GIVE_UP` sans être remplie).
    fn track_quests(&mut self, p: &Perception, cfg: &BotConfig) -> Option<u32> {
        let now = p.now;
        self.quest_skip.retain(|(_, until)| now < *until);
        self.gather_skip.retain(|(_, until)| now < *until);
        self.prep_tried.retain(|(_, until)| now < *until);
        for (id, _, done, _) in &self.quest_seen {
            if *done && !p.quests.iter().any(|q| q.id == *id) {
                self.stats.quests_done += 1;
            }
        }
        self.quest_seen.retain(|(id, ..)| p.quests.iter().any(|q| q.id == *id));
        for q in &p.quests {
            match self.quest_seen.iter_mut().find(|(id, ..)| *id == q.id) {
                Some(e) => {
                    e.2 = q.done;
                    // Une avancée hors des objectifs (entraînement) repousse l'abandon.
                    if e.3 != q.progress {
                        e.3 = q.progress;
                        e.1 = now;
                    }
                }
                None => {
                    if self.errand_kind == Errand::TakeQuest(q.id) || self.quest_skip.iter().any(|(id, _)| *id == q.id) {
                        self.stats.quests_taken += 1;
                    }
                    // Prise réussie : le délai posé à la prise ne retient pas sa remise.
                    self.quest_skip.retain(|(id, _)| *id != q.id);
                    self.quest_seen.push((q.id, now, q.done, q.progress));
                }
            }
        }
        if !cfg.quests || !matches!(self.mode, Mode::Autonomous) {
            return None;
        }
        self.quest_seen.iter().find(|(_, since, done, _)| !done && now.saturating_duration_since(*since) >= QUEST_GIVE_UP).map(|(id, ..)| *id)
    }

    /// Récolte d'un cadavre pour une quête en cours (bot autonome, sans cible ni agresseur) : s'en approcher, lancer la récolte,
    /// rester sur place le temps de la barre du client, puis récolter. Rend vrai quand le tour est pris par la récolte.
    fn harvest_tick(&mut self, p: &Perception, cfg: &BotConfig, out: &mut Vec<Action>) -> bool {
        let now = p.now;
        self.harvest_tried.retain(|(_, until)| now < *until);
        // (Le drapeau de combat dure encore après une victoire : c'est l'absence de cible et d'agresseur qui compte.)
        let threatened = self.target.is_some() || p.monsters.iter().any(|m| m.alive && m.aggro_me);
        if !cfg.quests || !matches!(self.mode, Mode::Autonomous) || threatened {
            self.harvest = None;
            return false;
        }
        if let Some((corpse, since)) = self.harvest {
            if now.saturating_duration_since(since) < HARVEST_TIME {
                return true;
            }
            out.push(Action::HarvestEnd(corpse));
            self.stats.harvests += 1;
            self.harvest = None;
            self.enter(BotState::Idle, now, "harvested");
            return true;
        }
        let Some(c) = p.corpse.filter(|c| !self.harvest_tried.iter().any(|(id, _)| *id == c.id)) else { return false };
        let d = p.me.pos.dist2d(c.pos);
        if d <= HARVEST_REACH {
            if p.me.moving() {
                out.push(Action::Stop);
            }
            out.push(Action::HarvestBegin(c.id));
            self.harvest = Some((c.id, now));
            self.harvest_tried.push((c.id, now + HARVEST_RETRY));
            self.nav.clear();
            self.enter(BotState::Idle, now, "harvest");
        } else {
            let spot = p.me.pos.at_distance_from(c.pos, HARVEST_REACH * 0.5);
            if p.me.dest.is_none_or(|dst| dst.dist2d(spot) > ARRIVAL_TOLERANCE) {
                out.push(Action::MoveTo(spot));
            }
        }
        true
    }

    /// Coin où chasser pour une quête en cours non remplie, s'il est loin du centre de chasse actuel et pas écarté.
    fn quest_area(&self, p: &Perception, cfg: &BotConfig) -> Option<Pos> {
        if !cfg.quests || !matches!(self.mode, Mode::Autonomous) {
            return None;
        }
        let here = cfg.explore_radius.max(1500.0);
        let center = self.camp.unwrap_or(p.me.pos);
        p.quests
            .iter()
            .filter(|q| !q.done)
            .filter_map(|q| q.area)
            .filter(|a| !(cfg.learn_from_deaths && self.caution.avoids(*a, p.now)))
            .filter(|a| a.dist2d(center) > here * 2.0 && a.dist2d(p.me.pos) <= cfg.max_travel_units && !self.refused.iter().any(|(r, _, around)| r.dist2d(*a) < here.max(*around)))
            .min_by(|a, b| a.dist2d(p.me.pos).total_cmp(&b.dist2d(p.me.pos)))
    }

    /// Parchemin de voyage à lire (`ArchBot.TravelScrolls`, hors combat) : pour une course à plus de
    /// `SCROLL_MIN_DISTANCE` dont le village est au moins trois fois plus près, un aller-retour si le bot chasse ici
    /// (il y reviendra), sinon un retour au village ; après la course, le retour à l'endroit quitté par l'aller-retour
    /// quand il est près du terrain de chasse visé.
    fn scroll_wanted(&self, p: &Perception, cfg: &BotConfig) -> Option<Action> {
        if !cfg.travel_scrolls || p.me.in_combat || !matches!(self.mode, Mode::Autonomous) || self.next_scroll.is_some_and(|t| p.now < t) {
            return None;
        }
        let s = &p.scrolls;
        let here = p.me.pos;
        let near = cfg.explore_radius.max(3000.0);
        if let Some(m) = self.errand {
            let far = here.dist2d(m);
            let village = s.village?;
            if far <= SCROLL_MIN_DISTANCE || village.dist2d(m) * 3.0 > far {
                return None;
            }
            let hunting_here = self.camp.is_some_and(|c| c.dist2d(here) <= near);
            return if s.roundtrip > 0 && (hunting_here || s.town == 0) {
                Some(Action::TownScroll { roundtrip: true })
            } else if s.town > 0 {
                Some(Action::TownScroll { roundtrip: false })
            } else {
                None
            };
        }
        let t = self.travel?;
        let back = s.return_point?;
        (back.dist2d(t) <= near && here.dist2d(t) > SCROLL_MIN_DISTANCE).then_some(Action::ScrollBack)
    }

    /// Réparation voulue (`ArchBot.Repairs`) : un objet porté sous `RepairBelowPercent`, de quoi payer, une place dans le
    /// sac pour l'y ranger le temps de la réparation.
    fn repair_wanted(&self, p: &Perception, cfg: &BotConfig) -> Option<Pos> {
        if !cfg.repairs || self.next_repair.is_some_and(|t| p.now < t) {
            return None;
        }
        let me = &p.me;
        let r = p.repairer?;
        (me.gear_condition * 100.0 < cfg.repair_below_pct && me.repair_cost > 0 && me.money >= me.repair_cost && me.free_slots >= 1).then_some(r)
    }

    /// Passage chez le marchand voulu (`ArchBot.Shopping`) : potions presque épuisées, sac presque plein, ou munitions
    /// au quart du stock visé (ou épuisées) chez un marchand qui en vend, de quoi en payer cent.
    fn shop_wanted(&self, p: &Perception, cfg: &BotConfig) -> Option<Pos> {
        if !cfg.shopping || self.next_errand.is_some_and(|t| p.now < t) {
            return None;
        }
        let m = p.merchant?;
        let low = cfg.potion_stock > 0 && p.me.hp_potions <= cfg.potion_stock / 4 && m.potion_price > 0 && p.me.money >= m.potion_price * 5;
        let full = p.me.free_slots <= 2 && p.me.junk_items >= 3;
        let ammo = match (p.me.ammo, m.ammo_price) {
            (Some(n), Some(price)) => cfg.ammo_stock > 0 && n <= cfg.ammo_stock / 4 && p.me.money >= price * 100 && p.me.free_slots >= 1,
            _ => false,
        };
        (low || full || ammo).then_some(m.pos)
    }

    /// Achat d'équipement voulu : une pièce meilleure que la sienne chez un marchand, de quoi la payer, deux places dans
    /// le sac, hors combat, `GEAR_COOLDOWN` après le précédent.
    fn gear_wanted(&self, p: &Perception) -> Option<Pos> {
        if p.me.in_combat || self.next_gear.is_some_and(|t| p.now < t) {
            return None;
        }
        p.gear.filter(|g| g.cost > 0 && p.me.money >= g.cost && p.me.free_slots >= 2).map(|g| g.at)
    }

    /// Course d'un compagnon (`ArchBot.CompanionErrands`) : réparation, marchand, puis équipement
    /// (`ArchBot.CompanionBuyGear`), aux mêmes seuils qu'un bot autonome, mais seulement s'il suit son maître, que celui-ci est vivant et ne se bat pas, et que la boutique est
    /// à `COMPANION_SHOP_RANGE` du maître (en ville) — jamais de voyage loin de lui.
    fn companion_errand(&self, p: &Perception, cfg: &BotConfig, c: &Companion) -> Option<(Pos, Errand)> {
        if !cfg.companion_errands || !matches!(c.order, Order::Follow) {
            return None;
        }
        let master = p.master.as_ref().filter(|m| !m.dead && m.attacking.is_none())?;
        let near = |at: &Pos| at.dist2d(master.pos) <= COMPANION_SHOP_RANGE && at.dist2d(p.me.pos) <= COMPANION_SHOP_RANGE * 1.5;
        if let Some(r) = self.repair_wanted(p, cfg).filter(near) {
            return Some((r, Errand::Repair));
        }
        if let Some(m) = self.shop_wanted(p, cfg).filter(near) {
            return Some((m, Errand::Shop));
        }
        self.gear_wanted(p).filter(|_| cfg.companion_buy_gear).filter(near).map(|at| (at, Errand::Gear))
    }

    /// Fin d'une course (faite, trop longue ou impossible) : la suivante du même motif attend `ERRAND_COOLDOWN`.
    fn end_errand(&mut self, now: Instant) {
        if self.errand.is_some() {
            match self.errand_kind {
                Errand::Shop => self.next_errand = Some(now + ERRAND_COOLDOWN),
                Errand::Repair => self.next_repair = Some(now + ERRAND_COOLDOWN),
                Errand::Gear => self.next_gear = Some(now + GEAR_COOLDOWN),
                Errand::TakeQuest(_) | Errand::TurnIn(_) => self.next_quest = Some(now + QUEST_COOLDOWN),
                Errand::Gather(_) => self.next_quest = Some(now + GATHER_COOLDOWN),
                Errand::Buy(_) | Errand::Prep(_) => self.next_quest = Some(now + QUEST_COOLDOWN),
            }
        }
        self.errand = None;
        self.errand_since = None;
        self.errand_fails = 0;
    }

    /// Course abandonnée (lieu injoignable, trop longue) : une course de quête met sa quête (ou, pour une préparation,
    /// son lieu) de côté dix minutes, pour que le bot passe à une autre au lieu de la retenter sans fin.
    fn abandon_errand(&mut self, now: Instant) {
        if let Some(m) = self.errand {
            match self.errand_kind {
                Errand::TakeQuest(id) | Errand::TurnIn(id) => self.quest_skip.push((id, now + QUEST_SKIP)),
                Errand::Buy(id) | Errand::Gather(id) => self.gather_skip.push((id, now + QUEST_SKIP)),
                Errand::Prep(_) => self.prep_tried.push((m, now + QUEST_SKIP)),
                Errand::Shop | Errand::Repair | Errand::Gear => {}
            }
        }
        self.end_errand(now);
    }

    /// Une étape sans chemin ou bloquée : comptée pour la course chez le marchand si elle est en cours (abandonnée au
    /// troisième échec), sinon pour le voyage vers un terrain de chasse.
    fn route_failed(&mut self, now: Instant) {
        self.no_route = true;
        self.route = None;
        if let (None, Some(r)) = (self.errand, self.portal) {
            // Portail de départ injoignable : le terrain visé est écarté.
            self.travel_fails += 1;
            if std::mem::take(&mut self.unreachable) || self.travel_fails >= TRAVEL_FAILS {
                self.refused.push((r.ground, now + REFUSE_GROUND_FOR, 0.0));
                self.portal = None;
                self.travel_fails = 0;
            }
            return;
        }
        if self.errand.is_some() {
            self.errand_fails += 1;
            if std::mem::take(&mut self.unreachable) || self.errand_fails >= TRAVEL_FAILS {
                self.abandon_errand(now);
            }
        } else {
            self.travel_failed(now);
        }
    }

    /// Une étape du voyage sans chemin ou bloquée : au troisième échec, le terrain est écarté dix minutes et le
    /// bot chasse là où il est.
    fn travel_failed(&mut self, now: Instant) {
        let unreachable = std::mem::take(&mut self.unreachable);
        let Some(t) = self.travel else { return };
        self.travel_fails += 1;
        if unreachable || self.travel_fails >= TRAVEL_FAILS {
            self.refused.push((t, now + REFUSE_GROUND_FOR, if unreachable { UNREACHABLE_RADIUS } else { 0.0 }));
            self.travel = None;
            self.travel_fails = 0;
        }
    }

    /// Classe du bot pour les rapports.
    pub fn class_name(p: &Perception) -> &'static str {
        match p.me.class {
            ClassKind::Melee => "melee",
            ClassKind::Ranged => "ranged",
            ClassKind::Caster => "caster",
            ClassKind::Unknown => "unknown",
        }
    }
}


/// Achat chez le marchand : de quoi revenir au stock visé de potions (la moitié en mana pour un lanceur de sorts) et
/// de munitions (le butin est vendu par l'hôte).
fn shop_order(p: &Perception, cfg: &BotConfig) -> Action {
    let hp = cfg.potion_stock.saturating_sub(p.me.hp_potions);
    let mp = if p.me.class == ClassKind::Caster { (cfg.potion_stock / 2).saturating_sub(p.me.mp_potions) } else { 0 };
    let ammo = p.me.ammo.map_or(0, |n| cfg.ammo_stock.saturating_sub(n));
    Action::Shop { hp_potions: hp, mp_potions: mp, ammo }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{GroundItemView, OpenTerrain, PlayerView};

    fn perception(now: Instant, me: SelfView) -> Perception<'static> {
        Perception::new(now, me, &OpenTerrain)
    }

    fn mob(id: u32, x: f32, aggro_me: bool) -> MonsterView {
        MonsterView { id, pos: Pos::new(x, 0.0, 0.0), level: 1, aggro_me, ..Default::default() }
    }

    #[test]
    fn riposte_puis_butin_puis_exploration() {
        let cfg = BotConfig::default();
        let mut b = Brain::new(1);
        let t0 = Instant::now();
        let me = SelfView { id: 7, pos: Pos::new(0.0, 0.0, 0.0), home: Pos::new(0.0, 0.0, 0.0), ..Default::default() };
        // Attaqué par un monstre : combat, attaque demandée.
        let mut p = perception(t0, me.clone());
        p.monsters.push(mob(0x5000_0001, 300.0, true));
        let out = b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Combat);
        assert!(out.contains(&Action::Attack(0x5000_0001)), "{out:?}");
        // Déjà en train d'attaquer : rien à redemander.
        let mut p = perception(t0 + Duration::from_secs(1), SelfView { attacking: Some(0x5000_0001), in_combat: true, ..me.clone() });
        p.monsters.push(mob(0x5000_0001, 300.0, true));
        assert!(b.think(&p, &cfg).is_empty());
        // Monstre mort, butin à nous : ramassage.
        let mut p = perception(t0 + Duration::from_secs(2), me.clone());
        p.monsters.push(MonsterView { alive: false, ..mob(0x5000_0001, 300.0, false) });
        p.items.push(GroundItemView { id: 0x3000_0001, pos: Pos::new(350.0, 0.0, 0.0), mine: true, gold: true });
        let out = b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Looting);
        assert_eq!(b.stats.kills, 1);
        assert!(out.contains(&Action::PickUp(0x3000_0001)), "{out:?}");
        // Plus rien : exploration (après l'équipement), un déplacement est demandé.
        let p = perception(t0 + Duration::from_secs(3), me.clone());
        let out = b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Exploring, "{out:?}");
        assert!(out.iter().any(|a| matches!(a, Action::MoveTo(_))) && out.contains(&Action::EquipUpgrades), "{out:?}");
    }

    #[test]
    fn mort_et_resurrection() {
        let cfg = BotConfig { resurrect_delay_secs: 8, ..Default::default() };
        let mut b = Brain::new(2);
        let t0 = Instant::now();
        let dead = SelfView { dead: true, hp: 0, ..Default::default() };
        assert!(b.think(&perception(t0, dead.clone()), &cfg).is_empty());
        assert_eq!((b.state, b.stats.deaths), (BotState::Dead, 1));
        assert!(b.think(&perception(t0 + Duration::from_secs(3), dead.clone()), &cfg).is_empty(), "on attend");
        let out = b.think(&perception(t0 + Duration::from_secs(9), dead.clone()), &cfg);
        assert_eq!((b.state, out), (BotState::Resurrecting, vec![Action::Resurrect]));
        assert!(b.think(&perception(t0 + Duration::from_secs(10), dead.clone()), &cfg).is_empty(), "pas de double demande");
        assert_eq!(b.think(&perception(t0 + Duration::from_secs(15), dead), &cfg), vec![Action::Resurrect], "relance");
        b.think(&perception(t0 + Duration::from_secs(16), SelfView::default()), &cfg);
        assert!(!b.state.is_dead());
    }

    #[test]
    fn fuite_et_repos() {
        let cfg = BotConfig::default();
        let mut b = Brain::new(3);
        let t0 = Instant::now();
        let me = SelfView { hp: 10, hp_max: 100, level: 5, home: Pos::new(3000.0, 0.0, 0.0), ..Default::default() };
        let mut p = perception(t0, me.clone());
        p.monsters.push(MonsterView { level: 5, ..mob(1, 100.0, true) });
        p.monsters.push(MonsterView { level: 5, ..mob(2, 200.0, true) });
        let out = b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Fleeing);
        assert!(out.contains(&Action::StopAttack) && out.contains(&Action::MoveTo(me.home)), "{out:?}");
        // Les monstres lâchent prise : après 3 s calmes, repos.
        let calm = perception(t0 + Duration::from_secs(1), SelfView { pos: Pos::new(2000.0, 0.0, 0.0), ..me.clone() });
        b.think(&calm, &cfg);
        assert_eq!(b.state, BotState::Fleeing);
        let calm = perception(t0 + Duration::from_secs(5), SelfView { pos: Pos::new(2900.0, 0.0, 0.0), ..me.clone() });
        let out = b.think(&calm, &cfg);
        assert_eq!(b.state, BotState::Recovering, "{out:?}");
        assert!(out.contains(&Action::Rest(true)));
        // Repos jusqu'à 85 %.
        b.think(&perception(t0 + Duration::from_secs(20), SelfView { hp: 70, ..me.clone() }), &cfg);
        assert_eq!(b.state, BotState::Recovering);
        let out = b.think(&perception(t0 + Duration::from_secs(40), SelfView { hp: 90, ..me }), &cfg);
        assert_ne!(b.state, BotState::Recovering);
        assert!(out.contains(&Action::Rest(false)));
    }

    #[test]
    fn compagnon_suit_et_obeit() {
        let cfg = BotConfig::default();
        let mut b = Brain::new(4);
        let t0 = Instant::now();
        b.hire(42, "Maitre", 300.0, (0, 1), t0);
        let me = SelfView { id: 7, pos: Pos::new(0.0, 0.0, 0.0), ..Default::default() };
        let master = PlayerView { id: 42, name: "Maitre".into(), pos: Pos::new(2000.0, 0.0, 0.0), ..Default::default() };
        let mut p = perception(t0, me.clone());
        p.master = Some(master.clone());
        let out = b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Following);
        let Some(Action::MoveTo(dest)) = out.iter().find(|a| matches!(a, Action::MoveTo(_))) else { panic!("{out:?}") };
        assert!((dest.dist2d(master.pos) - 300.0).abs() < 1.0);
        // Arrivé près du maître : à l'arrêt.
        let mut p = perception(t0 + Duration::from_secs(2), SelfView { pos: Pos::new(1750.0, 0.0, 0.0), ..me.clone() });
        p.master = Some(master.clone());
        b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Idle);
        // Le maître attaque : en défense, le compagnon prend sa cible.
        let mut p = perception(t0 + Duration::from_secs(3), SelfView { pos: Pos::new(1750.0, 0.0, 0.0), ..me.clone() });
        p.master = Some(PlayerView { attacking: Some(0x5000_0009), ..master.clone() });
        p.monsters.push(mob(0x5000_0009, 2200.0, false));
        let out = b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Combat);
        assert!(out.contains(&Action::Attack(0x5000_0009)));
        // « stay » puis « passive » : n'attaque plus, reste.
        assert!(b.command(&Command::Stance(Stance::Passive), me.pos, t0).contains("passive"));
        assert!(b.command(&Command::Stay, Pos::new(1750.0, 0.0, 0.0), t0).contains("reste"));
        let mut p = perception(t0 + Duration::from_secs(4), SelfView { pos: Pos::new(1750.0, 0.0, 0.0), ..me.clone() });
        p.master = Some(PlayerView { attacking: Some(0x5000_0009), ..master.clone() });
        p.monsters.push(mob(0x5000_0009, 2200.0, false));
        let out = b.think(&p, &cfg);
        assert!(!out.iter().any(|a| matches!(a, Action::Attack(_))), "{out:?}");
        assert_ne!(b.state, BotState::Combat);
        // « attack » force la cible du maître même en passif.
        b.command(&Command::Attack, me.pos, t0);
        let mut p = perception(t0 + Duration::from_secs(5), SelfView { pos: Pos::new(1750.0, 0.0, 0.0), ..me });
        p.master = Some(PlayerView { attacking: Some(0x5000_0009), ..master });
        p.monsters.push(mob(0x5000_0009, 2200.0, false));
        assert!(b.think(&p, &cfg).contains(&Action::Attack(0x5000_0009)));
        assert!(b.status_line().contains("compagnon de Maitre"));
        b.dismiss(t0);
        assert!(!b.is_companion());
    }

    #[test]
    fn exploration_s_eloigne_sans_proie_puis_campe() {
        let cfg = BotConfig { explore_radius: 1000.0, ..Default::default() };
        let mut b = Brain::new(11);
        let t0 = Instant::now();
        let me = SelfView { home: Pos::new(0.0, 0.0, 0.0), ..Default::default() };
        // Exploration sans aucun monstre : le facteur grandit à chaque arrivée.
        let mut t = t0;
        let mut arrivals = 0;
        while arrivals < 3 {
            let goal = b.navigation_goal();
            let pos = goal.unwrap_or(me.pos);
            t += Duration::from_secs(10);
            b.think(&perception(t, SelfView { pos, ..me.clone() }), &cfg);
            if goal.is_some() && b.navigation_goal().is_none() {
                arrivals += 1;
            }
        }
        assert!(b.explore_scale() > 1.5, "facteur {}", b.explore_scale());
        // Un monstre tué : le terrain de chasse devient le centre.
        let mut p = perception(t + Duration::from_secs(20), SelfView { pos: Pos::new(5000.0, 0.0, 0.0), ..me.clone() });
        p.monsters.push(mob(1, 5200.0, true));
        b.think(&p, &cfg);
        assert_eq!(b.state, BotState::Combat);
        let mut p = perception(t + Duration::from_secs(21), SelfView { pos: Pos::new(5000.0, 0.0, 0.0), ..me });
        p.monsters.push(MonsterView { alive: false, ..mob(1, 5200.0, false) });
        b.think(&p, &cfg);
        assert_eq!(b.camp(), Some(Pos::new(5000.0, 0.0, 0.0)));
        assert_eq!(b.explore_scale(), 1.0);
    }

    #[test]
    fn classe_a_distance_se_place() {
        let cfg = BotConfig::default();
        let mut b = Brain::new(5);
        let t0 = Instant::now();
        let me = SelfView { class: ClassKind::Ranged, attack_range: 1000.0, ..Default::default() };
        let mut p = perception(t0, me);
        p.monsters.push(mob(1, 3000.0, true));
        let out = b.think(&p, &cfg);
        // Trop loin : se place à ~85 % de (900 + 100), sans encore attaquer.
        let Some(Action::MoveTo(spot)) = out.iter().find(|a| matches!(a, Action::MoveTo(_))) else { panic!("{out:?}") };
        assert!((spot.dist2d(Pos::new(3000.0, 0.0, 0.0)) - 850.0).abs() < 1.0, "{spot:?}");
        assert!(!out.iter().any(|a| matches!(a, Action::Attack(_))));
    }

    #[test]
    fn cible_inaccessible_ecartee() {
        let cfg = BotConfig::default();
        let mut b = Brain::new(6);
        let t0 = Instant::now();
        let me = SelfView { level: 1, ..Default::default() };
        for s in 0..40 {
            let mut p = perception(t0 + Duration::from_secs(s), SelfView { attacking: Some(1), ..me.clone() });
            p.monsters.push(mob(1, 2000.0, false));
            b.think(&p, &cfg);
        }
        assert_eq!(b.stats.stuck, 1, "PV inchangés 25 s : écartée");
        let mut p = perception(t0 + Duration::from_secs(41), me);
        p.monsters.push(mob(1, 2000.0, false));
        b.think(&p, &cfg);
        assert_ne!(b.target(), Some(1));
    }

    #[test]
    fn progression_en_64_bits() {
        // Courbe de Webzen : au-delà du niveau 100, l'expérience dépasse 2³² ; gains et montées lus par différence.
        let cfg = BotConfig::default();
        let mut b = Brain::new(7);
        let t0 = Instant::now();
        let base = 600_000_000_000u64;
        let me = SelfView { level: 119, exp: 5_000_000_000, exp_next: 9_000_000_000, exp_total: base, ..Default::default() };
        b.think(&perception(t0, me.clone()), &cfg);
        assert_eq!((b.stats.level_ups, b.stats.exp_gained), (0, 0), "premier tour : référence seulement");
        // 5 000 000 000 points d'un coup, passage au niveau 120.
        b.think(&perception(t0 + Duration::from_secs(1), SelfView { level: 120, exp: 1_000_000_000, exp_next: 0, exp_total: base + 5_000_000_000, ..me.clone() }), &cfg);
        assert_eq!((b.stats.level_ups, b.stats.exp_gained), (1, 5_000_000_000));
        // Pénalité de mort : perte comptée à part.
        b.think(&perception(t0 + Duration::from_secs(2), SelfView { level: 120, exp: 400_000_000, exp_total: base + 4_400_000_000, ..me }), &cfg);
        assert_eq!((b.stats.exp_gained, b.stats.exp_lost), (5_000_000_000, 600_000_000));
        assert!(b.status_line().contains("5000000000 point(s) d'expérience"), "{}", b.status_line());
    }

    #[test]
    fn deplace_loin_du_point_d_ancrage() {
        // Point d'ancrage dans un autre village, à un million d'unités : l'exploration repart d'ici.
        let cfg = BotConfig::default();
        let mut b = Brain::new(8);
        let t0 = Instant::now();
        let me = SelfView { pos: Pos::new(-475_000.0, 0.0, -66_000.0), home: Pos::new(517_000.0, 0.0, 38_000.0), ..Default::default() };
        let out = b.think(&perception(t0, me.clone()), &cfg);
        let Some(Action::MoveTo(wp)) = out.iter().find(|a| matches!(a, Action::MoveTo(_))) else { panic!("{out:?} ; {}", b.status_line()) };
        assert!(wp.dist2d(me.pos) <= cfg.explore_radius + 1.0, "{wp:?}");
        assert_eq!(b.camp(), Some(me.pos));
    }
}
