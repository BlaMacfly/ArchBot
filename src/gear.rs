//! Valeur d'une pièce d'équipement : un bot porte (et achète) une pièce si elle vaut plus que tout ce qu'elle ôterait,
//! d'après ses caractéristiques et non plus le seul niveau d'objet.
//!
//! La valeur additionne, dans une même unité (points de dégâts ou de défense) :
//! - l'attaque : dégâts moyens (physiques, élémentaires et héroïques) d'une arme, par seconde (la vitesse d'attaque
//!   compte les coups par minute, comme le combat d'ArchCore) ; sans vitesse, les dégâts moyens tels quels ;
//! - la défense physique et héroïque, la moitié des défenses élémentaires, l'esquive et le blocage ;
//! - un cinquième des PV et de la précision en plus, et trois points par caractéristique en plus (anneaux).
//!
//! À valeur égale (deux pièces sans caractéristique de base, comme des bijoux dont tout vient des options), le niveau
//! d'objet départage, comme avant. Les options tirées à la création de l'objet, les sockets et le renforcement ne
//! sont pas comptés.

/// Caractéristiques de base d'une pièce (les données du modèle d'objet).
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
    /// Somme des caractéristiques en plus (constitution, force, intelligence, dextérité, sagesse).
    pub stat_bonus: i32,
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
            + f64::from(self.stat_bonus) * 3.0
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
        let elem = ItemStats { elem_defense: 8, extra_damage: (2, 4), stat_bonus: 1, ..Default::default() };
        assert_eq!(elem.value(), 4.0 + 3.0 + 3.0);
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
