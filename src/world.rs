//! Contrat entre le moteur et l'hôte : ce qu'un bot perçoit ([`Perception`]) et ce qu'il peut faire
//! ([`Action`]). L'hôte construit la perception à partir de l'état réel du serveur (rien n'est inventé ici) et
//! exécute les actions avec les fonctions du serveur.

use std::time::Instant;

/// Identifiant d'une entité du monde : CID d'un personnage, d'un monstre, IID d'un objet au sol.
pub type EntityId = u32;

/// Position dans le monde (unités du jeu ; X/Z au sol, Y la hauteur).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pos {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Pos {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Pos { x, y, z }
    }

    /// Distance horizontale (X/Z), comme le serveur la mesure.
    pub fn dist2d(self, o: Pos) -> f64 {
        let (dx, dz) = ((self.x - o.x) as f64, (self.z - o.z) as f64);
        (dx * dx + dz * dz).sqrt()
    }

    /// Point situé à `distance` unités de `self` en direction de `toward` (ou `toward` si plus proche).
    pub fn step_toward(self, toward: Pos, distance: f64) -> Pos {
        let total = self.dist2d(toward);
        if total <= distance || total <= 0.0 {
            return toward;
        }
        let k = (distance / total) as f32;
        Pos::new(self.x + (toward.x - self.x) * k, toward.y, self.z + (toward.z - self.z) * k)
    }

    /// Point situé à `distance` unités de `target`, du côté de `self` (pour se tenir à portée sans coller).
    pub fn at_distance_from(self, target: Pos, distance: f64) -> Pos {
        let total = self.dist2d(target);
        if total <= distance || total <= 0.0 {
            return self;
        }
        let k = ((total - distance) / total) as f32;
        Pos::new(self.x + (target.x - self.x) * k, target.y, self.z + (target.z - self.z) * k)
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// Terrain tel que le serveur le connaît : sol infranchissable, hauteur, régions sûres. ArchCore n'a pas de
/// NavMesh : sa carte est une grille de segments de 400 unités avec un bit « infranchissable ».
pub trait Terrain {
    /// Sol infranchissable (ou hors du monde) en (x, z).
    fn is_blocked(&self, x: f64, z: f64) -> bool;
    /// Hauteur du sol en (x, z), si elle est connue.
    fn height(&self, _x: f64, _z: f64) -> Option<f32> {
        None
    }
    /// Région sûre (village) en (x, z).
    fn is_safe(&self, _x: f64, _z: f64) -> bool {
        false
    }
    /// Un monstre qui attaque de lui-même un personnage de niveau `level`, et qui le dépasse de plus de `above` niveaux,
    /// garde l'endroit (x, z).
    fn threatened(&self, _x: f64, _z: f64, _level: i32, _above: i32) -> bool {
        false
    }
    /// Côté d'une cellule de la grille, en unités.
    fn cell_size(&self) -> f64 {
        400.0
    }
}

/// Terrain sans obstacle (tests, repli).
pub struct OpenTerrain;

impl Terrain for OpenTerrain {
    fn is_blocked(&self, _x: f64, _z: f64) -> bool {
        false
    }
}

/// Nature d'une classe d'ArchLord, d'après le champ `Class` de CharacterDataTable : 1 combattant (Knight,
/// Berserker, Swashbuckler, Slayer), 2 archer (Archer, Hunter, Ranger, Orbiter), 3 Scion, 4 lanceur (Mage,
/// Sorcerer, Elementalist, Summoner).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClassKind {
    Melee,
    Ranged,
    Caster,
    #[default]
    Unknown,
}

impl ClassKind {
    pub fn from_archlord(class: i32) -> Self {
        match class {
            1 | 3 => ClassKind::Melee,
            2 => ClassKind::Ranged,
            4 => ClassKind::Caster,
            _ => ClassKind::Unknown,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ClassKind::Melee => "melee",
            ClassKind::Ranged => "ranged",
            ClassKind::Caster => "caster",
            ClassKind::Unknown => "unknown",
        }
    }
}

/// Groupe du bot, tel que le serveur le tient.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartyView {
    pub leader: EntityId,
    pub members: Vec<EntityId>,
}

/// Ce que le bot sait de lui-même.
#[derive(Clone, Debug, PartialEq)]
pub struct SelfView {
    pub id: EntityId,
    pub name: String,
    pub pos: Pos,
    /// Destination de la marche en cours (le serveur avance le personnage lui-même).
    pub dest: Option<Pos>,
    pub hp: i32,
    pub hp_max: i32,
    pub mp: i32,
    pub mp_max: i32,
    pub level: i32,
    /// Expérience dans le niveau (64 bits : la courbe d'origine dépasse 2³² par niveau à partir du niveau 113).
    pub exp: u64,
    /// Expérience à réunir pour passer au niveau suivant ; 0 au niveau maximal ou si l'hôte ne la connaît pas.
    pub exp_next: u64,
    /// Expérience cumulée depuis le niveau 1 (niveaux passés + `exp`), tenue par l'hôte : les gains se lisent par
    /// différence d'un tour à l'autre, montée de niveau comprise.
    pub exp_total: u64,
    pub dead: bool,
    pub invincible: bool,
    /// Un coup donné ou reçu il y a moins de 10 s.
    pub in_combat: bool,
    /// Cible de l'attaque en cours.
    pub attacking: Option<EntityId>,
    pub casting: bool,
    pub class: ClassKind,
    /// Portée d'attaque (facteurs), en unités.
    pub attack_range: f64,
    /// Vitesse de course, en unités par seconde.
    pub run_speed: f64,
    pub hp_potions: u32,
    pub mp_potions: u32,
    /// Munitions de l'arme tenue (flèches d'un arc, carreaux d'une arbalète) ; `None` si elle n'en use pas.
    pub ammo: Option<u32>,
    pub free_slots: u32,
    pub party: Option<PartyView>,
    /// Point d'ancrage (lieu d'apparition ou village) : centre de l'exploration, refuge de la fuite.
    pub home: Pos,
    pub money: u64,
    /// Points de compétence disponibles (facteur « dirt » 5) : des compétences peuvent être apprises.
    pub skill_points: i32,
    /// Objets du sac qu'un marchand reprendrait et dont le bot n'a pas l'usage (butin, équipement moins bon).
    pub junk_items: u32,
    /// Effets durables qu'il porte (renforcements…).
    pub effects: Vec<ActiveEffect>,
    /// État de l'équipement porté : la plus basse part de durabilité restante (0 à 1) des objets qui s'usent ; 1 sans
    /// objet usé. `repair_cost` : prix de leur réparation, sans la taxe.
    pub gear_condition: f64,
    pub repair_cost: u64,
}

impl Default for SelfView {
    fn default() -> Self {
        SelfView {
            id: 0,
            name: String::new(),
            pos: Pos::default(),
            dest: None,
            hp: 100,
            hp_max: 100,
            mp: 50,
            mp_max: 50,
            level: 1,
            exp: 0,
            exp_next: 0,
            exp_total: 0,
            dead: false,
            invincible: false,
            in_combat: false,
            attacking: None,
            casting: false,
            class: ClassKind::Melee,
            attack_range: 50.0,
            run_speed: 1200.0,
            hp_potions: 0,
            mp_potions: 0,
            ammo: None,
            free_slots: 64,
            party: None,
            home: Pos::default(),
            money: 0,
            skill_points: 0,
            junk_items: 0,
            effects: Vec::new(),
            gear_condition: 1.0,
            repair_cost: 0,
        }
    }
}

impl SelfView {
    pub fn hp_ratio(&self) -> f64 {
        if self.hp_max <= 0 {
            1.0
        } else {
            (self.hp.max(0) as f64 / self.hp_max as f64).min(1.0)
        }
    }
    pub fn mp_ratio(&self) -> f64 {
        if self.mp_max <= 0 {
            1.0
        } else {
            (self.mp.max(0) as f64 / self.mp_max as f64).min(1.0)
        }
    }
    pub fn moving(&self) -> bool {
        self.dest.is_some()
    }
}

/// Un monstre vu par le bot.
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterView {
    pub id: EntityId,
    pub pos: Pos,
    pub level: i32,
    pub hp: i32,
    pub hp_max: i32,
    pub alive: bool,
    /// Attaquable et ciblable (type de personnage, forme).
    pub attackable: bool,
    /// Il a le bot, le maître du bot, un membre du groupe, ou quelqu'un d'autre parmi ses agresseurs.
    pub aggro_me: bool,
    pub aggro_master: bool,
    pub aggro_party: bool,
    pub aggro_others: bool,
    /// Rayon du corps (ajouté à la portée de l'attaquant).
    pub hit_range: f64,
    /// Monstre à tuer pour une quête en cours du bot (ou qui laisse un objet qu'elle demande).
    pub quest: bool,
    /// Distance à laquelle il attaque de lui-même un personnage du niveau du bot (0 : seulement s'il est frappé).
    pub aggressive: f64,
    /// Monstres à affronter à la fois si le bot l'attaque, lui compris (`targeting::set_packs`).
    pub pack: u32,
}

impl Default for MonsterView {
    fn default() -> Self {
        MonsterView {
            id: 0,
            pos: Pos::default(),
            level: 1,
            hp: 100,
            hp_max: 100,
            alive: true,
            attackable: true,
            aggro_me: false,
            aggro_master: false,
            aggro_party: false,
            aggro_others: false,
            hit_range: 100.0,
            quest: false,
            aggressive: 0.0,
            pack: 1,
        }
    }
}

/// Un effet durable porté (renforcement, affaiblissement) : la compétence qui l'a posé et sa famille (deux effets
/// de la même famille ne se cumulent pas ; 0 : aucune).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveEffect {
    pub tid: u32,
    pub family: i32,
}

/// L'effet de la compétence `tid` (famille `family`) est déjà porté, ou un effet de sa famille.
pub fn has_effect(effects: &[ActiveEffect], tid: u32, family: i32) -> bool {
    effects.iter().any(|e| e.tid == tid || family != 0 && e.family == family)
}

/// Un joueur (vrai ou bot) vu par le bot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerView {
    pub id: EntityId,
    pub name: String,
    pub pos: Pos,
    pub level: i32,
    pub dead: bool,
    pub attacking: Option<EntityId>,
    pub is_bot: bool,
    /// PV (0 au plus : inconnus, comptés pleins).
    pub hp: i32,
    pub hp_max: i32,
    pub effects: Vec<ActiveEffect>,
}

impl PlayerView {
    pub fn hp_ratio(&self) -> f64 {
        if self.hp_max <= 0 {
            1.0
        } else {
            (self.hp.max(0) as f64 / self.hp_max as f64).min(1.0)
        }
    }
}

/// Un objet au sol.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundItemView {
    pub id: EntityId,
    pub pos: Pos,
    /// Le bot a le droit de le ramasser maintenant (propriétaire, ou délai de propriété écoulé).
    pub mine: bool,
    pub gold: bool,
}

/// Une compétence connue du bot, avec les valeurs réelles de son niveau.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillView {
    /// Identifiant de session (celui que le serveur attend pour lancer).
    pub id: u32,
    pub tid: u32,
    pub name: String,
    pub level: u32,
    pub offensive: bool,
    /// Soigne (à l'application).
    pub heals: bool,
    pub on_self: bool,
    /// Peut viser un autre joueur (soin ou renforcement d'un ami).
    pub on_friend: bool,
    /// Purge : les alliés à qui elle retirerait un affaiblissement maintenant (et aucun renforcement).
    pub cures: Vec<EntityId>,
    /// Compétence de groupe : touche aussi les membres du groupe à `area` unités du lanceur.
    pub party: bool,
    /// Renforcement : amie, laisse un effet durable (`duration_ms`).
    pub buff: bool,
    /// Rayon de la zone, en unités (compétence de groupe).
    pub area: f64,
    pub duration_ms: u64,
    /// Famille de l'effet (0 : aucune).
    pub family: i32,
    pub needs_target: bool,
    pub ready: bool,
    /// Portée en unités ; 0 : portée d'attaque du personnage.
    pub range: f64,
    pub cost_mp: i32,
    pub cast_ms: u64,
}

/// Tout ce que le moteur sait d'un bot à un tour donné.
pub struct Perception<'a> {
    pub now: Instant,
    pub me: SelfView,
    pub monsters: Vec<MonsterView>,
    pub players: Vec<PlayerView>,
    pub items: Vec<GroundItemView>,
    pub skills: Vec<SkillView>,
    /// Le maître d'un compagnon, s'il est en jeu et à portée de perception.
    pub master: Option<PlayerView>,
    pub terrain: &'a dyn Terrain,
    /// Un vrai joueur est assez près pour voir le bot (sinon l'hôte peut ralentir sa pensée).
    pub real_player_near: bool,
    /// Terrains de chasse proposés par l'hôte pour le niveau du bot (centres de zones peuplées de monstres de sa
    /// fenêtre de niveau), du plus proche au plus lointain ; vide si l'hôte n'en propose pas.
    pub hunting_grounds: Vec<Pos>,
    /// Marchand le plus proche qui vend une potion de vie à la mesure du bot (s'il y en a un à distance de voyage).
    pub merchant: Option<MerchantView>,
    /// Réparateur le plus proche (forgeron… : où l'aborder), à distance de voyage.
    pub repairer: Option<Pos>,
    /// Marchand le plus proche qui vend en or une pièce d'équipement meilleure que celle portée, à la portée de sa
    /// bourse (s'il y en a un à distance de voyage).
    pub gear: Option<GearOffer>,
    /// Quêtes de chasse en cours du bot.
    pub quests: Vec<QuestView>,
    /// Quête de chasse que le bot pourrait prendre : la plus proche, chez un PNJ à distance de voyage.
    pub quest_offer: Option<QuestOffer>,
    /// Itinéraires par un portail vers un terrain de chasse de son niveau, du moins long au plus long.
    pub portal_routes: Vec<PortalRoute>,
    /// Cadavre le plus proche que le bot peut récolter pour une quête en cours (compétence et outil en main).
    pub corpse: Option<CorpseView>,
    /// Parchemins de voyage portés et où ils mènent.
    pub scrolls: ScrollView,
}

/// Parchemins de voyage portés : « Passport » (retour au village), « Roundtrip Passport » (aller-retour, qui garde
/// l'endroit quitté pour y revenir).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollView {
    /// Village où mène un retour (point de résurrection de la région de rattachement le plus proche), si le bot porte
    /// un parchemin de retour ou d'aller-retour.
    pub village: Option<Pos>,
    /// Parchemins de retour et d'aller-retour portés.
    pub town: u32,
    pub roundtrip: u32,
    /// Endroit où ramène l'aller-retour lu (le bouton de retour du client), s'il y en a un.
    pub return_point: Option<Pos>,
}

/// Cadavre à récolter : son identifiant et sa position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CorpseView {
    pub id: EntityId,
    pub pos: Pos,
}

/// Quête en cours : objectifs remplis, PNJ où la rendre (où l'aborder), coin où chasser ce qu'il reste à tuer (point
/// d'apparition le plus proche d'un monstre demandé), objet du monde où ramasser ce qu'il reste à réunir (où
/// l'aborder).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuestView {
    pub id: u32,
    pub done: bool,
    pub turn_in: Option<Pos>,
    pub area: Option<Pos>,
    pub gather: Option<Pos>,
    /// Le reste rempli, objet à rapporter vendu en boutique : où l'acheter et ce qu'il coûtera au plus.
    pub purchase: Option<QuestPurchase>,
    /// Objet à rapporter qui se récolte sur des cadavres ou se fabrique, sans la compétence, la recette ou l'outil
    /// qu'il faut : où les obtenir (PNJ de production, puis marchand de l'outil) et ce qu'il en coûtera au plus.
    pub harvest_prep: Option<QuestPurchase>,
    /// Objet à rapporter à fabriquer, tout en main (matériaux, compétence, recette, outil) : le fabriquer.
    pub craft: bool,
    /// Avancée qui ne se voit pas dans les objectifs (expérience de la compétence de production qu'un entraînement fait
    /// monter avant la recette demandée) : tant qu'elle change, la quête n'est pas abandonnée.
    pub progress: u64,
}

/// Achat d'un objet de quête : marchand qui le vend (où l'aborder) et coût prévu, taxe comprise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuestPurchase {
    pub at: Pos,
    pub cost: u64,
}

/// Équipement à acheter : où aborder le marchand, et le prix des pièces prévues (taxe comprise).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GearOffer {
    pub at: Pos,
    pub cost: u64,
}

/// Quête proposée : son numéro et où aborder le PNJ qui la donne.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuestOffer {
    pub id: u32,
    pub giver: Pos,
}

/// Trajets en portail d'un itinéraire, au plus (recherche élargie comprise).
pub const MAX_PORTAL_HOPS: usize = 6;

/// Recherche élargie : quand rien ne convient à `ArchBot.MaxTravelUnits`, l'hôte propose des terrains de chasse jusqu'à
/// autant de fois cette distance (250 000 unités par défaut : huit minutes de marche, ce qui sépare les grandes villes
/// des zones de bas niveau).
pub const FAR_TRAVEL: f64 = 5.0;

/// Un trajet en portail : l'aborder en `depart`, arriver autour de `landing`, pour `fee` pièces sans la taxe. `id` :
/// le trajet pour l'hôte.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PortalHop {
    pub id: u32,
    pub depart: Pos,
    pub landing: Pos,
    pub fee: u64,
}

/// Itinéraire par portail : marcher jusqu'au portail de départ (`depart` : où l'aborder), s'y faire téléporter
/// (arrivée autour de `landing`), prendre de même les trajets suivants (`then`, dans l'ordre), puis marcher jusqu'au
/// terrain de chasse `ground`. `id` : le premier trajet pour l'hôte ; `fee` : le prix de tout l'itinéraire, sans la
/// taxe.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PortalRoute {
    pub id: u32,
    pub depart: Pos,
    pub landing: Pos,
    pub ground: Pos,
    pub fee: u64,
    pub then: [Option<PortalHop>; MAX_PORTAL_HOPS - 1],
    /// Marche de la dernière arrivée au terrain, obstacles contournés, si l'hôte la connaît (0 sinon : à vol d'oiseau).
    pub on_foot: f64,
}

impl PortalRoute {
    /// Itinéraire fait des trajets `hops` (au moins un, `MAX_PORTAL_HOPS` au plus), puis de la marche jusqu'à `ground`.
    pub fn chain(hops: &[PortalHop], ground: Pos) -> Option<Self> {
        let (first, rest) = hops.split_first()?;
        if rest.len() >= MAX_PORTAL_HOPS {
            return None;
        }
        let mut then = [None; MAX_PORTAL_HOPS - 1];
        for (slot, h) in then.iter_mut().zip(rest) {
            *slot = Some(*h);
        }
        Some(PortalRoute { id: first.id, depart: first.depart, landing: first.landing, ground, fee: hops.iter().map(|h| h.fee).sum(), then, on_foot: 0.0 })
    }

    /// Trajets de l'itinéraire, dans l'ordre (le premier compris).
    pub fn hops(&self) -> Vec<PortalHop> {
        let own = self.fee - self.then.iter().flatten().map(|h| h.fee).sum::<u64>().min(self.fee);
        std::iter::once(PortalHop { id: self.id, depart: self.depart, landing: self.landing, fee: own }).chain(self.then.iter().flatten().copied()).collect()
    }

    /// Ce qui reste de l'itinéraire une fois le premier trajet fait ; `None` s'il n'y en avait qu'un.
    pub fn next_leg(&self) -> Option<Self> {
        let hops = self.hops();
        (hops.len() > 1).then(|| Self::chain(&hops[1..], self.ground)).flatten().map(|r| PortalRoute { on_foot: self.on_foot, ..r })
    }

    /// Longueur à pied depuis `from` : jusqu'au premier portail, d'une arrivée au portail suivant, puis de la dernière
    /// arrivée au terrain.
    pub fn walk(&self, from: Pos) -> f64 {
        let hops = self.hops();
        let mut d = from.dist2d(self.depart);
        for w in hops.windows(2) {
            d += w[0].landing.dist2d(w[1].depart);
        }
        d + hops.last().map_or(self.landing, |h| h.landing).dist2d(self.ground).max(self.on_foot)
    }
}

/// Un marchand vu par le moteur : où l'aborder, le prix d'une potion de vie à la mesure du bot (sans la taxe), et
/// celui d'une munition de son arme s'il en vend (`None` sinon ; 0 : gratuite).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MerchantView {
    pub pos: Pos,
    pub potion_price: u64,
    pub ammo_price: Option<u64>,
}

impl<'a> Perception<'a> {
    pub fn new(now: Instant, me: SelfView, terrain: &'a dyn Terrain) -> Self {
        Perception {
            now,
            me,
            monsters: Vec::new(),
            players: Vec::new(),
            items: Vec::new(),
            skills: Vec::new(),
            master: None,
            terrain,
            real_player_near: true,
            hunting_grounds: Vec::new(),
            merchant: None,
            repairer: None,
            gear: None,
            quests: Vec::new(),
            quest_offer: None,
            portal_routes: Vec::new(),
            corpse: None,
            scrolls: ScrollView::default(),
        }
    }

    pub fn monster(&self, id: EntityId) -> Option<&MonsterView> {
        self.monsters.iter().find(|m| m.id == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PotionKind {
    Hp,
    Mp,
}

/// Ce qu'un bot demande à l'hôte. L'hôte applique les règles du serveur : une action impossible est
/// simplement sans effet (le moteur le constate au tour suivant).
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Courir jusqu'à un point (le serveur avance le personnage).
    MoveTo(Pos),
    Stop,
    /// Prendre un monstre pour cible : le serveur s'approche et frappe au rythme de la vitesse d'attaque.
    Attack(EntityId),
    StopAttack,
    Cast { skill: u32, target: EntityId },
    Potion(PotionKind),
    PickUp(EntityId),
    /// Résurrection au village (ou au point de la zone), comme le bouton du client.
    Resurrect,
    /// Équiper les meilleurs objets portables de l'inventaire.
    EquipUpgrades,
    /// Apprendre et améliorer les compétences de sa classe avec les points disponibles.
    LearnSkills,
    /// Se reposer (immobile) ou reprendre.
    Rest(bool),
    Say(String),
    Whisper { to: EntityId, text: String },
    PartyInvite(EntityId),
    PartyLeave,
    /// Chez le marchand à portée : vendre les objets sans usage, puis acheter ces nombres de potions de vie et de
    /// mana et de munitions de son arme au plus (l'hôte applique prix, taxe et place dans le sac).
    Shop { hp_potions: u32, mp_potions: u32, ammo: u32 },
    /// Chez le réparateur à portée : faire réparer l'équipement porté usé (l'hôte applique prix, taxe et règles).
    Repair,
    /// Au portail de départ d'un itinéraire : s'y faire téléporter (l'hôte applique portée, prix, race, combat).
    UsePortal { route: u32 },
    /// Chez le PNJ qui la donne, à portée : prendre la quête.
    AcceptQuest(u32),
    /// Chez le PNJ qui la reprend, à portée : rendre la quête (objectifs remplis).
    CompleteQuest(u32),
    /// Abandonner la quête.
    AbandonQuest(u32),
    /// Près de l'objet du monde d'une quête en cours : y ramasser ce qu'elle demande (un exemplaire).
    GatherQuest(u32),
    /// Chez le marchand : acheter l'objet que demande la quête.
    BuyForQuest(u32),
    /// Chez le marchand : acheter les pièces d'équipement meilleures que celles portées, que la bourse permet.
    BuyGear,
    /// Chez le PNJ qui enseigne la récolte ou le marchand qui vend son outil : se préparer à récolter ce que demande
    /// la quête (apprendre la compétence, acheter l'outil).
    PrepareHarvest(u32),
    /// Près du cadavre : lancer la récolte (le serveur le réserve au bot).
    HarvestBegin(EntityId),
    /// La barre de récolte écoulée : récolter le cadavre.
    HarvestEnd(EntityId),
    /// Fabriquer l'objet que demande la quête (cuisine, alchimie).
    CraftForQuest(u32),
    /// Lire un parchemin de retour au village (`roundtrip` : un aller-retour, qui garde l'endroit quitté) ; l'hôte
    /// applique combat, région et restrictions de l'objet.
    TownScroll { roundtrip: bool },
    /// Revenir à l'endroit quitté par un aller-retour.
    ScrollBack,
    /// Trace pour le journal de l'hôte (mode debug).
    Note(String),
}

impl Action {
    pub fn kind(&self) -> &'static str {
        match self {
            Action::MoveTo(_) => "move",
            Action::Stop => "stop",
            Action::Attack(_) => "attack",
            Action::StopAttack => "stop_attack",
            Action::Cast { .. } => "cast",
            Action::Potion(_) => "potion",
            Action::PickUp(_) => "pickup",
            Action::Resurrect => "resurrect",
            Action::EquipUpgrades => "equip",
            Action::LearnSkills => "learn",
            Action::Rest(_) => "rest",
            Action::Say(_) => "say",
            Action::Whisper { .. } => "whisper",
            Action::PartyInvite(_) => "party_invite",
            Action::PartyLeave => "party_leave",
            Action::Shop { .. } => "shop",
            Action::Repair => "repair",
            Action::UsePortal { .. } => "portal",
            Action::AcceptQuest(_) => "quest_accept",
            Action::CompleteQuest(_) => "quest_complete",
            Action::AbandonQuest(_) => "quest_abandon",
            Action::GatherQuest(_) => "quest_gather",
            Action::BuyForQuest(_) => "quest_buy",
            Action::BuyGear => "gear_buy",
            Action::PrepareHarvest(_) => "harvest_prep",
            Action::HarvestBegin(_) => "harvest",
            Action::HarvestEnd(_) => "harvest_end",
            Action::CraftForQuest(_) => "quest_craft",
            Action::TownScroll { .. } => "town_scroll",
            Action::ScrollBack => "scroll_back",
            Action::Note(_) => "note",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometrie() {
        let a = Pos::new(0.0, 0.0, 0.0);
        let b = Pos::new(3000.0, 10.0, 4000.0);
        assert_eq!(a.dist2d(b), 5000.0);
        assert_eq!(a.step_toward(b, 1000.0), Pos::new(600.0, 10.0, 800.0));
        assert_eq!(a.step_toward(b, 9000.0), b, "plus près que la distance : on y est");
        let c = a.at_distance_from(b, 1000.0);
        assert!((c.dist2d(b) - 1000.0).abs() < 1e-3);
        assert_eq!(b.at_distance_from(b, 100.0), b);
    }

    #[test]
    fn classes() {
        assert_eq!(ClassKind::from_archlord(1), ClassKind::Melee);
        assert_eq!(ClassKind::from_archlord(2), ClassKind::Ranged);
        assert_eq!(ClassKind::from_archlord(3), ClassKind::Melee, "Scion");
        assert_eq!(ClassKind::from_archlord(4), ClassKind::Caster);
        assert_eq!(ClassKind::from_archlord(9), ClassKind::Unknown);
    }

    #[test]
    fn jauges() {
        let me = SelfView { hp: 25, hp_max: 100, mp: 0, mp_max: 0, ..Default::default() };
        assert_eq!(me.hp_ratio(), 0.25);
        assert_eq!(me.mp_ratio(), 1.0, "sans PM : jauge pleine");
    }

    #[test]
    fn itineraire_a_plusieurs_portails() {
        let a = PortalHop { id: 1, depart: Pos::new(1000.0, 0.0, 0.0), landing: Pos::new(50_000.0, 0.0, 0.0), fee: 100 };
        let b = PortalHop { id: 2, depart: Pos::new(52_000.0, 0.0, 0.0), landing: Pos::new(90_000.0, 0.0, 0.0), fee: 40 };
        let ground = Pos::new(93_000.0, 0.0, 0.0);
        let r = PortalRoute::chain(&[a, b], ground).unwrap();
        assert_eq!((r.id, r.fee), (1, 140));
        assert_eq!(r.hops(), vec![a, b]);
        assert_eq!(r.walk(Pos::new(0.0, 0.0, 0.0)), 1000.0 + 2000.0 + 3000.0);
        let n = r.next_leg().unwrap();
        assert_eq!((n.id, n.fee, n.hops().len(), n.ground), (2, 40, 1, ground));
        assert!(n.next_leg().is_none());
        // Marche réelle connue : elle compte à la place du vol d'oiseau, et suit l'itinéraire.
        let detour = PortalRoute { on_foot: 9000.0, ..r };
        assert_eq!(detour.walk(Pos::new(0.0, 0.0, 0.0)), 1000.0 + 2000.0 + 9000.0);
        assert_eq!(detour.next_leg().unwrap().on_foot, 9000.0);
        assert!(PortalRoute::chain(&[], ground).is_none());
        assert!(PortalRoute::chain(&[a; MAX_PORTAL_HOPS + 1], ground).is_none() && PortalRoute::chain(&[a; MAX_PORTAL_HOPS], ground).is_some(), "trop de trajets");
        // Un itinéraire d'un seul trajet, écrit à la main, garde son prix.
        let seul = PortalRoute { id: 3, fee: 70, ..Default::default() };
        assert_eq!(seul.hops()[0].fee, 70);
    }
}
