//! Valeur d'une pièce d'équipement : un bot porte (et achète) une pièce si elle vaut plus que tout ce qu'elle ôterait,
//! d'après ses caractéristiques et non plus le seul niveau d'objet.
//!
//! La valeur additionne, dans une même unité (points de dégâts ou de défense) :
//! - l'attaque : dégâts moyens (physiques, élémentaires et héroïques) d'une arme, par seconde (la vitesse d'attaque
//!   compte les coups par minute, comme le combat d'ArchCore) ; sans vitesse, les dégâts moyens tels quels ;
//! - la défense physique et héroïque, la moitié des défenses élémentaires, l'esquive (des bottes et des options), le
//!   blocage, la résistance physique, et la moitié du blocage des compétences ;
//! - un dixième des PV en plus : la table d'options d'origine donne les mêmes paliers à 1 point de dégâts et à 10 PV
//!   (1 à 24 et 10 à 240) ; un vingtième des PM (un dixième pour un lanceur de sorts) ; un cinquième de la précision ;
//! - la vitesse d'attaque qu'une pièce autre que l'arme ajoute (`haste`) ;
//! - les caractéristiques en plus, pesées selon la classe de celui qui porte la pièce (`stat_weights`) ;
//! - les options à déclenchement (`Procs`), comptées à leur effet moyen en combat : dégâts par seconde des coups
//!   critiques et des blessures ; un point par pour cent de coups adverses évités (cible étourdie, coup reçu changé en
//!   PV), comme l'esquive ; PV et PM rendus toutes les dix secondes au même prix que les PV et PM en plus.
//!
//! L'hôte compte dans ces caractéristiques tout ce que l'exemplaire apporte : modèle, renforcement, pierres et runes
//! serties, options. Il les calcule sur le personnage sans équipement : la valeur d'une pièce ne dépend pas de ce qui
//! est porté, donc deux pièces ne peuvent pas s'échanger sans fin.
//!
//! À valeur égale, le niveau d'objet départage.

use crate::world::ClassKind;

/// PV qui valent un point de dégâts ou de défense (paliers de la table d'options d'origine).
const HP_PER_POINT: f64 = 10.0;

/// Dégâts moyens d'un coup d'une arme ordinaire, par niveau (armes de rang 1 de la table d'objets : 28 vers le niveau 15,
/// 69 vers 45, 156 vers 85).
const ORDINARY_HIT: f64 = 1.8;

/// Coup moyen supposé d'un porteur de niveau `level`, pour peser la vitesse et les critiques d'une pièce qui n'est pas
/// l'arme : il ne dépend pas de l'arme tenue, sinon deux pièces pourraient s'échanger sans fin.
pub fn ordinary_hit(level: i64) -> f64 {
    level.max(1) as f64 * ORDINARY_HIT
}

/// Valeur d'un PM : un lanceur de sorts en dépend deux fois plus.
fn mp_weight(class: ClassKind) -> f64 {
    if class == ClassKind::Caster { 0.1 } else { 0.05 }
}

/// Valeur d'un point de chaque caractéristique (constitution, force, intelligence, dextérité, sagesse), selon la
/// classe, d'après les formules d'ArchCore :
/// - dégâts moyens ajoutés à chaque coup (`combat::Attacker::damage_range`, un coup par seconde à peu près) : force
///   0,342 au corps à corps ; dextérité 0,228 et force 0,114 au tir ; intelligence 0,41 en magie ;
/// - PV et PM (`character::derive_points`) : 8 PV par constitution, 5,38 PM par sagesse ;
/// - précision et esquive (`character::ratings`) : 0,6 et 0,4 par dextérité.
pub fn stat_weights(class: ClassKind) -> [f64; 5] {
    // Corps à corps : force / 3 à force × 0,35. Tir : x = dextérité × 2/9 + force / 9, de x à 1,05 x. Magie :
    // intelligence × 0,4 à × 0,42.
    const MELEE_STR: f64 = (1.0 / 3.0 + 0.35) / 2.0;
    const RANGED: f64 = 1.025;
    let (strength, intel, dex) = match class {
        ClassKind::Ranged => (RANGED / 9.0, 0.0, RANGED * 2.0 / 9.0),
        ClassKind::Caster => (0.0, 0.41, 0.0),
        ClassKind::Melee | ClassKind::Unknown => (MELEE_STR, 0.0, 0.0),
    };
    [8.0 / HP_PER_POINT, strength, intel, dex + 0.6 / 5.0 + 0.4, 5.38 * mp_weight(class)]
}

/// Options à déclenchement d'une pièce : chances en pour cent, durées en secondes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Procs {
    /// Coups par seconde du porteur (0 : un) et dégâts moyens d'un coup.
    pub hits: f64,
    pub hit: f64,
    /// Coup critique : chance, et dégâts en pour cent d'un coup normal.
    pub crit: (f64, f64),
    /// Blessure d'un coup : chance, durée, dégâts par seconde.
    pub wound: (f64, f64, f64),
    /// Étourdissement de la cible d'un coup : chance, durée.
    pub stun: (f64, f64),
    /// Coup reçu changé en PV (il ne blesse pas et soigne) : chance, part rendue en pour cent.
    pub drain: (f64, f64),
    /// PV et PM rendus toutes les dix secondes.
    pub regen: (i32, i32),
}

impl Procs {
    /// Part du temps (0 à 1) où un effet d'un coup est en place : il se renouvelle, il ne s'empile pas.
    fn uptime(&self, (rate, secs): (f64, f64)) -> f64 {
        let hits = if self.hits > 0.0 { self.hits } else { 1.0 };
        1.0 - (1.0 - (rate / 100.0).clamp(0.0, 1.0)).powf(secs.max(0.0) * hits)
    }

    fn value(&self, class: ClassKind) -> f64 {
        let hits = if self.hits > 0.0 { self.hits } else { 1.0 };
        let crit = self.crit.0.clamp(0.0, 100.0) / 100.0 * (self.crit.1 - 100.0).max(0.0) / 100.0 * self.hit * hits;
        let wound = self.uptime((self.wound.0, self.wound.1)) * self.wound.2;
        let stun = self.uptime(self.stun) * 100.0;
        let drain = self.drain.0.clamp(0.0, 80.0) * (1.0 + self.drain.1.max(0.0) / 100.0);
        crit + wound + stun + drain + f64::from(self.regen.0) / HP_PER_POINT + f64::from(self.regen.1) * mp_weight(class)
    }
}

/// Ce qu'une pièce apporte à un porteur d'une classe donnée (voir le module).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemStats {
    /// Niveau d'objet (niveau requis).
    pub level: i64,
    pub weapon: bool,
    /// Dégâts physiques (min, max).
    pub damage: (i32, i32),
    /// Dégâts élémentaires et héroïques : somme des minima et des maxima.
    pub extra_damage: (i32, i32),
    /// Coups par minute (0 : non précisé).
    pub atk_speed: i32,
    pub defense: i32,
    /// Somme des défenses élémentaires.
    pub elem_defense: i32,
    pub heroic_defense: i32,
    pub hp: i32,
    pub mp: i32,
    /// Précision en plus.
    pub ar: i32,
    /// Esquive et chance de bloquer.
    pub pdr: i32,
    pub block: i32,
    /// Résistance physique et blocage des compétences, en pour cent.
    pub resist: i32,
    pub skill_block: i32,
    /// Dégâts par seconde qu'ajoute la vitesse d'attaque d'une pièce autre que l'arme.
    pub haste: f64,
    /// Options à déclenchement.
    pub procs: Procs,
    /// Caractéristiques en plus : constitution, force, intelligence, dextérité, sagesse.
    pub stat_bonus: [i32; 5],
    /// Classe de celui qui porterait la pièce (poids des caractéristiques).
    pub wearer: ClassKind,
}

impl ItemStats {
    /// Valeur de la pièce (voir le module).
    pub fn value(&self) -> f64 {
        let avg = f64::from(self.damage.0 + self.damage.1 + self.extra_damage.0 + self.extra_damage.1.max(self.extra_damage.0)) / 2.0;
        let attack = if self.weapon && self.atk_speed > 0 { avg * f64::from(self.atk_speed) / 60.0 } else { avg };
        attack
            + self.haste
            + self.procs.value(self.wearer)
            + f64::from(self.defense + self.heroic_defense + self.pdr + self.block + self.resist)
            + f64::from(self.elem_defense + self.skill_block) / 2.0
            + f64::from(self.hp) / HP_PER_POINT
            + f64::from(self.mp) * mp_weight(self.wearer)
            + f64::from(self.ar) / 5.0
            + self.stat_bonus.iter().zip(stat_weights(self.wearer)).map(|(n, w)| f64::from(*n) * w).sum::<f64>()
    }
}

/// Valeur de ce que porter une pièce ôterait (la somme : l'arme et le bouclier qu'une arme à deux mains remplace).
pub fn replaced_value(replaced: &[ItemStats]) -> f64 {
    replaced.iter().map(ItemStats::value).sum()
}

/// `new` vaut mieux que tout ce qu'elle ôterait (`replaced`, vide : la partie est libre) : valeur plus haute, ou valeur
/// égale et niveau d'objet plus haut que le plus haut des pièces ôtées.
pub fn better(new: &ItemStats, replaced: &[ItemStats]) -> bool {
    if replaced.is_empty() {
        return true;
    }
    let (v, old) = (new.value(), replaced_value(replaced));
    const EPS: f64 = 1e-6;
    if v > old + EPS {
        return true;
    }
    v >= old - EPS && replaced.iter().all(|r| new.level > r.level)
}

/// Gain qu'une pièce achetée doit apporter, en part de la valeur de ce qu'elle ôterait.
const BUY_MIN_GAIN: f64 = 0.1;

/// `new` vaut la peine d'être achetée : nettement mieux (`BUY_MIN_GAIN`) que ce qu'elle ôterait. Une pièce trouvée, elle,
/// est portée au moindre gain (`better`).
pub fn worth_buying(new: &ItemStats, replaced: &[ItemStats]) -> bool {
    let g = gain(new, replaced);
    g > 0.0 && g >= BUY_MIN_GAIN * replaced_value(replaced)
}

/// Gain de valeur, pour classer les achats (les plus grands progrès d'abord).
pub fn gain(new: &ItemStats, replaced: &[ItemStats]) -> f64 {
    new.value() - replaced_value(replaced)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weapon(level: i64, min: i32, max: i32, speed: i32) -> ItemStats {
        ItemStats { level, weapon: true, damage: (min, max), atk_speed: speed, ..Default::default() }
    }

    fn armor(level: i64, defense: i32, hp: i32) -> ItemStats {
        ItemStats { level, defense, hp, ..Default::default() }
    }

    #[test]
    fn valeur_des_pieces() {
        // Dégâts moyens par seconde : (10 + 20) / 2 × 120 / 60.
        assert_eq!(weapon(1, 10, 20, 120).value(), 30.0);
        assert_eq!(weapon(1, 10, 20, 0).value(), 15.0, "sans vitesse : dégâts moyens");
        assert_eq!(armor(1, 10, 50).value(), 15.0);
        let elem = ItemStats { elem_defense: 8, extra_damage: (2, 4), ..Default::default() };
        assert_eq!(elem.value(), 4.0 + 3.0);
    }

    #[test]
    fn caracteristiques_selon_la_classe() {
        let ring = |bonus: [i32; 5], wearer| ItemStats { level: 10, stat_bonus: bonus, wearer, ..Default::default() };
        let (strength, intel, dex, con) = ([0, 5, 0, 0, 0], [0, 0, 5, 0, 0], [0, 0, 0, 5, 0], [5, 0, 0, 0, 0]);
        // Un mage préfère l'intelligence, un guerrier la force, un archer la dextérité.
        assert!(better(&ring(intel, ClassKind::Caster), &[ring(strength, ClassKind::Caster)]));
        assert!(!better(&ring(intel, ClassKind::Melee), &[ring(strength, ClassKind::Melee)]));
        assert!(better(&ring(dex, ClassKind::Ranged), &[ring(strength, ClassKind::Ranged)]));
        // Valeurs : 5 × 0,41 pour le mage ; 5 × 0,342 pour le guerrier.
        assert!((ring(intel, ClassKind::Caster).value() - 2.05).abs() < 1e-9);
        assert!((ring(strength, ClassKind::Melee).value() - 5.0 * (1.0 / 3.0 + 0.35) / 2.0).abs() < 1e-9);
        // Constitution : 8 PV par point, comme 8 PV en plus ; sagesse : 5,38 PM, deux fois plus utiles à un mage.
        let hp = ItemStats { hp: 40, ..Default::default() };
        assert!((ring(con, ClassKind::Melee).value() - hp.value()).abs() < 1e-9);
        let (mage, warrior) = (stat_weights(ClassKind::Caster), stat_weights(ClassKind::Melee));
        assert!((mage[4] - 2.0 * warrior[4]).abs() < 1e-12 && warrior[4] > 0.0);
        // Dextérité : précision et esquive pour tous, dégâts en plus pour l'archer.
        assert!(warrior[3] > 0.0 && stat_weights(ClassKind::Ranged)[3] > warrior[3]);
    }

    #[test]
    fn achat_seulement_si_nettement_mieux() {
        let worn = [armor(10, 20, 0)];
        assert!(better(&armor(10, 21, 0), &worn) && !worth_buying(&armor(10, 21, 0), &worn), "+5 % : portée, pas achetée");
        assert!(worth_buying(&armor(10, 22, 0), &worn), "+10 %");
        assert!(worth_buying(&armor(1, 1, 0), &[]), "partie libre");
        assert!(!worth_buying(&armor(12, 20, 0), &worn), "seul le niveau d'objet diffère");
    }

    #[test]
    fn options_de_l_exemplaire() {
        // Deux épées du même modèle : celle dont les options ajoutent des dégâts l'emporte, jamais l'inverse.
        let (plain, sharp) = (weapon(10, 20, 30, 60), weapon(10, 26, 36, 60));
        assert!(better(&sharp, &[plain]) && !better(&plain, &[sharp]));
        // Gants : la vitesse d'attaque et la résistance physique comptent.
        let gloves = armor(10, 5, 0);
        assert!(better(&ItemStats { haste: 1.5, ..gloves }, &[gloves]));
        assert!(better(&ItemStats { resist: 2, ..gloves }, &[gloves]));
    }

    #[test]
    fn options_a_declenchement() {
        let gloves = armor(10, 5, 0);
        let with = |procs| ItemStats { procs: Procs { hits: 1.0, hit: 50.0, ..procs }, ..gloves };
        let gain = |procs| with(procs).value() - gloves.value();
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        // Critique : 10 % de chance d'un coup à 150 % ajoutent 5 % des dégâts ; des dégâts critiques sans chance, rien.
        assert!(near(gain(Procs { crit: (10.0, 150.0), ..Default::default() }), 2.5));
        assert!(near(gain(Procs { crit: (0.0, 50.0), ..Default::default() }), 0.0));
        assert!(near(gain(Procs { crit: (10.0, 90.0), ..Default::default() }), 0.0), "jamais un malus");
        // Blessure de 40 dégâts par seconde pendant 6 s, une chance sur cinquante : en place 11 % du temps.
        assert!(near(gain(Procs { wound: (2.0, 6.0, 40.0), ..Default::default() }), 40.0 * (1.0 - 0.98f64.powi(6))));
        // Étourdir 1 s une fois sur vingt-cinq évite 4 % des coups ; un coup changé en PV est évité et soigne.
        assert!(near(gain(Procs { stun: (4.0, 1.0), ..Default::default() }), 4.0));
        assert!(near(gain(Procs { drain: (10.0, 20.0), ..Default::default() }), 12.0));
        // Régénération : au prix des PV et des PM.
        assert!(near(gain(Procs { regen: (20, 0), ..Default::default() }), 2.0));
        assert!(near(gain(Procs { regen: (0, 40), ..Default::default() }), 2.0));
        // Une arme à peine plus forte ne remplace pas celle qui blesse souvent ; une bien plus forte, si.
        let sharp = ItemStats { procs: Procs { hits: 1.0, hit: 30.0, wound: (8.0, 6.0, 100.0), ..Default::default() }, ..weapon(10, 30, 30, 60) };
        assert!(!better(&weapon(11, 33, 33, 60), &[sharp]));
        assert!(better(&weapon(20, 90, 90, 60), &[sharp]));
        // Le coup d'une arme ordinaire suit les niveaux.
        assert!(near(ordinary_hit(50), 90.0) && ordinary_hit(0) > 0.0);
    }

    #[test]
    fn meilleure_piece() {
        // Partie libre : toujours mieux.
        assert!(better(&armor(1, 1, 0), &[]));
        // Une arme plus basse mais bien plus forte l'emporte ; une plus haute mais plus faible, non.
        assert!(better(&weapon(8, 30, 40, 60), &[weapon(10, 20, 30, 60)]));
        assert!(!better(&weapon(12, 10, 20, 60), &[weapon(10, 20, 30, 60)]));
        // Une arme lente aux gros coups contre une rapide : les dégâts par seconde départagent.
        assert!(!better(&weapon(10, 40, 40, 30), &[weapon(10, 20, 20, 80)]));
        // À deux mains : comparée à l'arme et au bouclier ensemble.
        let (sword, shield) = (weapon(10, 20, 20, 60), armor(10, 15, 0));
        assert!(!better(&weapon(12, 30, 30, 60), &[sword, shield]), "30 contre 20 + 15");
        assert!(better(&weapon(12, 40, 40, 60), &[sword, shield]));
        // Sans caractéristique de base (bijoux) : le niveau départage, comme avant.
        let ring = |level| ItemStats { level, ..Default::default() };
        assert!(better(&ring(12), &[ring(10)]));
        assert!(!better(&ring(10), &[ring(10)]), "même pièce : pas d'échange sans fin");
        assert!(!better(&ring(8), &[ring(10)]));
        // Valeur égale, niveau plus haut : mieux ; aucun aller-retour possible entre deux pièces.
        let (a, b) = (armor(10, 20, 0), armor(12, 20, 0));
        assert!(better(&b, &[a]) && !better(&a, &[b]));
        assert_eq!(gain(&weapon(1, 30, 30, 60), &[weapon(1, 10, 10, 60)]), 20.0);
    }
}
