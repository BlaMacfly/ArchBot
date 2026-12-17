//! Prudence : ce qu'un bot retient de ses morts, et l'estimation d'un combat perdu.
//!
//! Un bot qui meurt ne retourne pas au même endroit : le lieu est évité un temps, plus long à chaque mort au même
//! endroit. Chaque mort ajoute aussi un cran de prudence (monstres plus faibles, moins nombreux à la fois), qu'une série
//! de victoires ou un niveau gagné enlève. Un terrain d'où il doit fuir encore et encore, sans y gagner entre-temps, lui
//! apprend la même chose sans qu'il y meure.
//!
//! [`Pulse`] mesure sur quelques secondes les PV perdus par le bot et ceux que perdent ses agresseurs : quand le bot
//! tombera avant eux, il fuit tout de suite au lieu d'attendre d'être à 20 % de ses PV (les monstres courent souvent plus
//! vite qu'un personnage : partir tôt est ce qui sauve).

use crate::config::BotConfig;
use crate::world::{EntityId, MonsterView, Pos, SelfView};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Rayon d'un lieu dangereux : deux morts plus proches que cela comptent au même endroit.
pub const SPOT_RADIUS: f64 = 4000.0;
/// Durée d'évitement après une mort ; elle double à chaque mort au même endroit, jusqu'à [`AVOID_MAX`].
pub const AVOID_FIRST: Duration = Duration::from_secs(15 * 60);
pub const AVOID_MAX: Duration = Duration::from_secs(2 * 3600);
/// Lieux retenus au plus (les plus anciens partent d'abord).
const SPOTS: usize = 16;
/// Crans de prudence au plus.
pub const MAX_NOTCH: i32 = 4;
/// Victoires de suite qui enlèvent un cran.
pub const KILLS_PER_NOTCH: u32 = 40;
/// Fuites au même endroit en [`FLEES_WITHIN`] qui en font un lieu à éviter, si le bot n'a pas gagné [`KILLS_FORGIVE`]
/// combats de suite entre-temps.
pub const FLEES_TO_AVOID: usize = 3;
pub const FLEES_WITHIN: Duration = Duration::from_secs(20 * 60);
pub const KILLS_FORGIVE: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    pos: Pos,
    deaths: u32,
    until: Instant,
}

/// Mémoire des morts d'un bot.
#[derive(Clone, Debug, Default)]
pub struct Caution {
    spots: Vec<Spot>,
    notch: i32,
    kills: u32,
    /// Fuites récentes, et victoires depuis la dernière.
    flees: Vec<(Pos, Instant)>,
    since_flee: u32,
}

impl Caution {
    /// Fuite depuis `pos` ; vrai si c'est une de trop à cet endroit : il est évité comme après une mort.
    pub fn fled(&mut self, pos: Pos, now: Instant) -> bool {
        self.since_flee = 0;
        self.flees.retain(|(_, at)| now.saturating_duration_since(*at) < FLEES_WITHIN);
        self.flees.push((pos, now));
        if self.flees.iter().filter(|(p, _)| p.dist2d(pos) < SPOT_RADIUS).count() < FLEES_TO_AVOID {
            return false;
        }
        self.learn(pos, now);
        true
    }

    /// Mort en `pos`.
    pub fn died(&mut self, pos: Pos, now: Instant) {
        self.learn(pos, now);
    }

    fn learn(&mut self, pos: Pos, now: Instant) {
        self.flees.retain(|(p, _)| p.dist2d(pos) >= SPOT_RADIUS);
        self.notch = (self.notch + 1).min(MAX_NOTCH);
        self.kills = 0;
        let near = self.spots.iter().position(|s| s.pos.dist2d(pos) < SPOT_RADIUS);
        let deaths = near.map(|i| self.spots.remove(i).deaths).unwrap_or(0) + 1;
        let wait = AVOID_FIRST.saturating_mul(1 << (deaths - 1).min(8)).min(AVOID_MAX);
        self.spots.push(Spot { pos, deaths, until: now + wait });
        if self.spots.len() > SPOTS {
            self.spots.remove(0);
        }
    }

    pub fn killed(&mut self) {
        self.since_flee += 1;
        if self.since_flee >= KILLS_FORGIVE {
            self.flees.clear();
        }
        self.kills += 1;
        if self.kills >= KILLS_PER_NOTCH {
            self.relax();
        }
    }

    pub fn levelled_up(&mut self) {
        self.relax();
    }

    fn relax(&mut self) {
        self.kills = 0;
        self.notch = (self.notch - 1).max(0);
    }

    /// Le lieu est près d'une mort récente, ou de fuites répétées.
    pub fn avoids(&self, at: Pos, now: Instant) -> bool {
        self.spots.iter().any(|s| now < s.until && s.pos.dist2d(at) < SPOT_RADIUS)
    }

    /// Crans de prudence (0 : aucune mort récente).
    pub fn notch(&self) -> i32 {
        self.notch
    }

    /// Réglages du bot selon sa prudence : à chaque cran, la fenêtre de niveau des proies descend d'un niveau et deux
    /// monstres de moins à la fois (au moins un).
    pub fn tune<'c>(&self, cfg: &'c BotConfig) -> Cow<'c, BotConfig> {
        if self.notch == 0 || !cfg.learn_from_deaths {
            return Cow::Borrowed(cfg);
        }
        let mut c = cfg.clone();
        c.target_level_above -= self.notch;
        c.target_level_below += self.notch;
        if c.max_pack > 0 {
            c.max_pack = c.max_pack.saturating_sub(2 * self.notch as u32).max(1);
        }
        Cow::Owned(c)
    }

    /// Fenêtre de niveau (au-dessous, au-dessus) où chercher un terrain de chasse.
    pub fn level_window(&self, cfg: &BotConfig) -> (i32, i32) {
        let c = self.tune(cfg);
        (c.target_level_below, c.target_level_above)
    }
}

/// Durée sur laquelle un combat est mesuré, et durée au moins avant d'en tirer une conclusion.
const PULSE_WINDOW: Duration = Duration::from_secs(8);
const PULSE_MIN: Duration = Duration::from_millis(2500);
/// Part des dégâts reçus maintenant qu'il faut compter jusqu'à la fin du combat : les agresseurs tombent un à un.
const DECLINE: f64 = 0.6;
/// Au-dessus de cette part de PV, le bot ne fuit pas sur une simple estimation.
pub const LOSING_BELOW: f64 = 0.6;

/// Mesure d'un combat : PV du bot perdus et rendus, PV perdus par ses agresseurs.
#[derive(Clone, Debug, Default)]
pub struct Pulse {
    /// Instant, variation des PV du bot (négative : perdus), PV perdus par les agresseurs.
    log: VecDeque<(Instant, i32, i64)>,
    since: Option<Instant>,
    hp: i32,
    foes: Vec<(EntityId, i32)>,
}

impl Pulse {
    pub fn clear(&mut self) {
        *self = Pulse::default();
    }

    /// Nouveau tour : `monsters` vus ; hors de tout combat, la mesure repart de zéro.
    pub fn observe(&mut self, me: &SelfView, monsters: &[MonsterView], now: Instant) {
        let foes: Vec<(EntityId, i32)> = monsters.iter().filter(|m| m.alive && m.aggro_me).map(|m| (m.id, m.hp)).collect();
        if foes.is_empty() && !self.foes.iter().any(|(id, _)| monsters.iter().any(|m| m.id == *id)) {
            self.clear();
            self.hp = me.hp;
            return;
        }
        if self.since.is_none() {
            self.since = Some(now);
        } else {
            let dealt: i64 = self
                .foes
                .iter()
                .map(|(id, before)| {
                    let left = monsters.iter().find(|m| m.id == *id).map(|m| if m.alive { m.hp } else { 0 }).unwrap_or(*before);
                    (*before - left).max(0) as i64
                })
                .sum();
            self.log.push_back((now, me.hp - self.hp, dealt));
        }
        while self.log.front().is_some_and(|(t, ..)| now.saturating_duration_since(*t) > PULSE_WINDOW) {
            self.log.pop_front();
        }
        self.hp = me.hp;
        self.foes = foes;
    }

    /// Le bot tombera avant ses agresseurs au rythme mesuré, potions comprises.
    pub fn losing(&self, me: &SelfView, now: Instant) -> bool {
        let Some(since) = self.since else { return false };
        let span = now.saturating_duration_since(since).min(PULSE_WINDOW);
        if span < PULSE_MIN || self.foes.is_empty() || me.hp_ratio() > LOSING_BELOW {
            return false;
        }
        let secs = span.as_secs_f64();
        let net = -self.log.iter().map(|(_, d, _)| *d as i64).sum::<i64>() as f64 / secs;
        if net <= 0.0 {
            return false;
        }
        let dealt = self.log.iter().map(|(.., d)| *d).sum::<i64>() as f64 / secs;
        let left: i64 = self.foes.iter().map(|(_, hp)| *hp as i64).sum();
        let decline = if self.foes.len() > 1 { DECLINE } else { 1.0 };
        // Temps pour les abattre tous ; sans dégâts infligés, jamais.
        dealt <= 0.0 || (me.hp as f64) < net * decline * left as f64 / dealt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Pos {
        Pos::new(x, 0.0, 0.0)
    }

    #[test]
    fn lieu_de_mort_evite_de_plus_en_plus_longtemps() {
        let t0 = Instant::now();
        let mut c = Caution::default();
        assert!(!c.avoids(at(0.0), t0));
        c.died(at(0.0), t0);
        assert!(c.avoids(at(3000.0), t0 + Duration::from_secs(60)) && !c.avoids(at(5000.0), t0));
        assert!(!c.avoids(at(0.0), t0 + AVOID_FIRST), "quinze minutes après la première mort");
        // Seconde mort au même endroit, même après l'évitement : deux fois plus long.
        let t1 = t0 + AVOID_FIRST;
        c.died(at(1000.0), t1);
        assert!(c.avoids(at(1000.0), t1 + AVOID_FIRST) && !c.avoids(at(1000.0), t1 + AVOID_FIRST * 2));
        for _ in 0..40 {
            c.died(at(0.0), t1);
        }
        assert!(!c.avoids(at(0.0), t1 + AVOID_MAX), "deux heures au plus");
        // Les lieux retenus sont bornés.
        for i in 0..50 {
            c.died(at(10_000.0 * i as f32), t1);
        }
        assert_eq!(c.spots.len(), SPOTS);
    }

    #[test]
    fn fuites_repetees_comme_une_mort() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut c = Caution::default();
        assert!(!c.fled(at(0.0), s(0)) && !c.fled(at(1000.0), s(60)));
        assert!(!c.avoids(at(0.0), s(60)));
        // Ailleurs : ne compte pas pour cet endroit.
        assert!(!c.fled(at(20_000.0), s(90)));
        assert!(c.fled(at(500.0), s(120)), "troisième fuite au même endroit");
        assert!(c.avoids(at(0.0), s(120)) && !c.avoids(at(20_000.0), s(120)));
        assert_eq!(c.notch(), 1);
        // Le compte repart de zéro.
        assert!(!c.fled(at(500.0), s(130)));
        // Un terrain où il gagne entre deux fuites reste bon, et des fuites espacées ne s'ajoutent pas.
        let mut w = Caution::default();
        for n in 0..6 {
            assert!(!w.fled(at(0.0), s(60 * n)));
            for _ in 0..KILLS_FORGIVE {
                w.killed();
            }
        }
        let mut r = Caution::default();
        for n in 0..6 {
            assert!(!r.fled(at(0.0), s(700 * n)));
        }
    }

    #[test]
    fn crans_de_prudence() {
        let cfg = BotConfig { target_level_above: 2, target_level_below: 6, max_pack: 5, ..Default::default() };
        let t0 = Instant::now();
        let mut c = Caution::default();
        assert!(matches!(c.tune(&cfg), Cow::Borrowed(_)));
        c.died(at(0.0), t0);
        let one = c.tune(&cfg).into_owned();
        assert_eq!((one.target_level_below, one.target_level_above, one.max_pack), (7, 1, 3));
        for _ in 0..9 {
            c.died(at(0.0), t0);
        }
        let most = c.tune(&cfg).into_owned();
        assert_eq!((c.notch(), most.target_level_below, most.target_level_above, most.max_pack), (MAX_NOTCH, 10, -2, 1));
        assert_eq!(c.level_window(&cfg), (10, -2));
        // Sans limite de meute réglée, la prudence n'en invente pas ; option coupée : réglages inchangés.
        assert_eq!(c.tune(&BotConfig { max_pack: 0, ..cfg.clone() }).max_pack, 0);
        assert_eq!(c.level_window(&BotConfig { learn_from_deaths: false, ..cfg.clone() }), (6, 2));
        // Quarante victoires ou un niveau : un cran de moins.
        for _ in 0..KILLS_PER_NOTCH {
            c.killed();
        }
        assert_eq!(c.notch(), 3);
        for _ in 0..5 {
            c.levelled_up();
        }
        assert_eq!(c.notch(), 0);
    }

    fn foe(id: u32, hp: i32) -> MonsterView {
        MonsterView { id, hp, hp_max: 600, aggro_me: true, ..Default::default() }
    }

    #[test]
    fn combat_perdu_ou_gagne() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let me = |hp: i32| SelfView { hp, hp_max: 700, ..Default::default() };
        // Trois monstres de 600 PV : -100 PV par seconde au bot, -60 aux monstres.
        let mut p = Pulse::default();
        for n in 0..4u64 {
            let mobs = [foe(1, 600 - 60 * n as i32), foe(2, 600), foe(3, 600)];
            p.observe(&me(700 - 100 * n as i32), &mobs, s(n));
        }
        assert!(p.losing(&me(400), s(3)));
        assert!(!p.losing(&me(500), s(3)), "encore 71 % de ses PV");
        // Un seul monstre presque mort : le combat se gagne.
        let mut w = Pulse::default();
        for n in 0..4u64 {
            w.observe(&me(500 - 50 * n as i32), &[foe(1, 400 - 100 * n as i32)], s(n));
        }
        assert!(!w.losing(&me(350), s(3)));
        // Les potions compensent les coups : pas perdu.
        let mut h = Pulse::default();
        for n in 0..4u64 {
            h.observe(&me(300), &[foe(1, 600), foe(2, 600)], s(n));
        }
        assert!(!h.losing(&me(300), s(3)));
        // Trop tôt pour conclure, puis combat fini : mesure effacée.
        let mut e = Pulse::default();
        e.observe(&me(300), &[foe(1, 600)], s(0));
        e.observe(&me(200), &[foe(1, 600)], s(1));
        assert!(!e.losing(&me(200), s(1)));
        e.observe(&me(200), &[], s(5));
        assert!(!e.losing(&me(200), s(9)) && e.since.is_none());
    }
}
