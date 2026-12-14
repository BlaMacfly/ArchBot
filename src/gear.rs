//! Valeur d'une pièce d'équipement : un bot porte (et achète) une pièce si elle vaut plus que tout ce qu'elle ôterait,
//! d'après ses caractéristiques et non plus le seul niveau d'objet.
//!
//! La valeur additionne, dans une même unité (points de dégâts ou de défense) :
//! - l'attaque : dégâts moyens (physiques, élémentaires et héroïques) d'une arme, par seconde (la vitesse d'attaque
//!   compte les coups par minute, comme le combat d'ArchCore) ; sans vitesse, les dégâts moyens tels quels ;
//! - la défense physique et héroïque, la moitié des défenses élémentaires, l'esquive et le blocage ;
//! - un cinquième des PV et de la précision en plus ;
//! - les caractéristiques en plus (anneaux…), pesées selon la classe de celui qui porte la pièce : les dégâts moyens
//!   qu'un point ajoute à chaque coup dans la formule d'ArchCore (`combat::Attacker::damage_range`). Corps à corps :
//!   force 0,342 ; tir : dextérité 0,228 et force 0,114 ; magie : intelligence 0,41. La constitution et la sagesse
//!   n'entrent dans aucune formule d'ArchCore : elles ne comptent pas. Ces dégâts par coup sont comptés comme par
//!   seconde (un coup par seconde à peu près).
//!
//! À valeur égale (deux pièces sans caractéristique de base, comme des bijoux dont tout vient des options), le niveau
//! d'objet départage, comme avant. Les options tirées à la création de l'objet, les sockets et le renforcement ne
//! sont pas comptés.

use crate::world::ClassKind;

/// Dégâts moyens par coup qu'ajoute un point de chaque caractéristique (constitution, force, intelligence,
/// dextérité, sagesse), selon la classe (formule de dégâts d'ArchCore : voir le module).
pub fn stat_weights(class: ClassKind) -> [f64; 5] {
    // Corps à corps : force / 3 à force × 0,35. Tir : x = dextérité × 2/9 + force / 9, de x à 1,05 x. Magie :
    // intelligence × 0,4 à × 0,42.
    const MELEE_STR: f64 = (1.0 / 3.0 + 0.35) / 2.0;
    const RANGED: f64 = 1.025;
    match class {
        ClassKind::Ranged => [0.0, RANGED / 9.0, 0.0, RANGED * 2.0 / 9.0, 0.0],
        ClassKind::Caster => [0.0, 0.0, 0.41, 0.0, 0.0],
        ClassKind::Melee | ClassKind::Unknown => [0.0, MELEE_STR, 0.0, 0.0, 0.0],
    }
}

/// Caractéristiques de base d'une pièce (les données du modèle d'objet), vues par un porteur d'une classe donnée.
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
    /// Précision en plus.
    pub ar: i32,
    /// Esquive et chance de bloquer.
    pub pdr: i32,
    pub block: i32,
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
            + f64::from(self.defense + self.heroic_defense + self.pdr + self.block)
            + f64::from(self.elem_defense) / 2.0
            + f64::from(self.hp + self.ar) / 5.0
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
        assert_eq!(armor(1, 10, 50).value(), 20.0);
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
        // Valeurs : 5 × 0,41 pour le mage ; 5 × 0,342 pour le guerrier ; la constitution ne compte pas.
        assert!((ring(intel, ClassKind::Caster).value() - 2.05).abs() < 1e-9);
        assert!((ring(strength, ClassKind::Melee).value() - 5.0 * (1.0 / 3.0 + 0.35) / 2.0).abs() < 1e-9);
        assert_eq!(ring(con, ClassKind::Melee).value(), 0.0);
        // L'archer compte aussi la force, à moitié de la dextérité.
        let w = stat_weights(ClassKind::Ranged);
        assert!((w[3] - 2.0 * w[1]).abs() < 1e-12);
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
