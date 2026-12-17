//! Scénarios du moteur dans un monde simulé (voir `common/mod.rs`). Ce sont des **tests unitaires du
//! moteur** : ils ne prouvent rien sur le serveur réel ni sur le client ArchLord (voir `docs/TESTS.md`).

mod common;

use archbot::ai::brain::Order;
use archbot::commands::Command;
use archbot::world::*;
use archbot::{BotConfig, BotState, Brain, Errand};
use common::*;

fn cfg() -> BotConfig {
    BotConfig { explore_radius: 3000.0, ..Default::default() }
}

/// Test 2 — Déplacement : un bot autonome se fixe un but d'exploration et l'atteint dans la tolérance.
#[test]
fn deplacement_atteint_la_destination() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    let mut brain = Brain::new(1);
    let cfg = cfg();
    let mut goal = None;
    let mut reached = false;
    for _ in 0..600 {
        let actions = {
            let p = sim.perceive();
            brain.think(&p, &cfg)
        };
        sim.apply(&actions);
        if let Some(g) = brain.navigation_goal() {
            goal = Some(g);
        }
        if let Some(g) = goal {
            if brain.state != BotState::Exploring && sim.me.pos.dist2d(g) <= 150.0 {
                reached = true;
                break;
            }
        }
        sim.step(0.5);
    }
    assert!(goal.is_some(), "un but d'exploration a été choisi");
    assert!(reached, "destination atteinte dans la tolérance : position {:?}, but {:?}", sim.me.pos, goal);
}

/// Test 2 bis — Obstacles : un mur entre le bot et son but ; il le contourne sans jamais marcher sur une case bloquée.
#[test]
fn deplacement_contourne_les_obstacles() {
    let mut sim = Sim::new(warrior(1, Pos::new(200.0, 0.0, 200.0)));
    // Enceinte autour du point d'ancrage avec une ouverture au nord : tout but hors de l'enceinte oblige à passer par la porte.
    sim.terrain.wall_x(-4, -4, 4);
    sim.terrain.wall_x(4, -4, 4);
    sim.terrain.wall_z(-4, -4, 4);
    sim.terrain.wall_z(4, -4, 1);
    sim.terrain.wall_z(4, 3, 4);
    let mut brain = Brain::new(7);
    let cfg = BotConfig { explore_radius: 5000.0, ..Default::default() };
    sim.run(&mut brain, &cfg, 400.0, 0.5);
    assert_eq!(sim.blocked_steps, 0, "le bot a traversé un mur {} fois ; trace : {:?}", sim.blocked_steps, sim.trace);
    assert!(brain.stats.explorations >= 2, "plusieurs explorations : {:?}", brain.stats);
}

/// Test 2 ter — Enfermé : arrêté sur un pâté de sol bloqué, ou dans une enceinte sans porte loin de son point d'ancrage, le
/// bot rejoint le sol libre et repart.
#[test]
fn bot_enferme_sort_et_repart() {
    for start in [Pos::new(20_200.0, 0.0, 200.0), Pos::new(20_200.0, 0.0, 4200.0)] {
        let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
        // Pâté bloqué de 5 × 5 cellules autour du premier départ, enceinte fermée autour du second.
        for x in 48..=52 {
            sim.terrain.wall_x(x, -2, 2);
        }
        sim.terrain.wall_x(47, 7, 13);
        sim.terrain.wall_x(53, 7, 13);
        sim.terrain.wall_z(7, 47, 53);
        sim.terrain.wall_z(13, 47, 53);
        sim.me.pos = start;
        let mut brain = Brain::new(7);
        let cfg = BotConfig { explore_radius: 5000.0, ..Default::default() };
        sim.run(&mut brain, &cfg, 300.0, 0.5);
        assert_eq!(brain.stats.ways_out, 1, "{start:?} : {:?}", sim.trace);
        assert!(brain.stats.explorations >= 3, "{start:?} : {:?}", brain.stats);
        assert!(sim.me.pos.dist2d(start) > 1200.0, "{:?}", sim.me.pos);
    }
}

/// Test 2 quater — Long voyage : une chaîne de montagnes de 48 000 unités barre la route du seul terrain de chasse ; le bot
/// en fait le tour sans la traverser et y chasse.
#[test]
fn long_voyage_autour_du_relief() {
    let mut sim = Sim::new(warrior(5, Pos::new(200.0, 0.0, 200.0)));
    sim.terrain.wall_x(20, -60, 60);
    sim.terrain.wall_x(21, -60, 60);
    let ground = Pos::new(30_200.0, 0.0, 200.0);
    for i in 0..6u32 {
        sim.mobs.push(Mob::new(0x5000_0500 + i, Pos::new(ground.x + 400.0 * i as f32, 0.0, ground.z), 4, 60, 2));
    }
    sim.scan_radius = Some(4000.0);
    sim.hunting_grounds = vec![ground];
    let mut brain = Brain::new(41);
    sim.run(&mut brain, &cfg(), 600.0, 0.5);
    assert!(brain.stats.kills >= 3, "{:?} ; en {:?} ; {:?}", brain.stats, sim.me.pos, sim.trace);
    assert_eq!(sim.blocked_steps, 0);
}

/// Un terrain lointain sans aucun chemin (enclos) est écarté dès la recherche, avec ses voisins : le bot ne marche pas
/// vers lui et part aussitôt vers le suivant.
#[test]
fn terrain_lointain_sans_chemin_ecarte() {
    let mut sim = Sim::new(warrior(5, Pos::new(200.0, 0.0, 200.0)));
    let (closed, next_to, open) = (Pos::new(30_200.0, 0.0, 200.0), Pos::new(32_200.0, 0.0, 200.0), Pos::new(-38_000.0, 0.0, 200.0));
    sim.terrain.wall_x(70, -15, 15);
    sim.terrain.wall_x(90, -15, 15);
    sim.terrain.wall_z(-15, 70, 90);
    sim.terrain.wall_z(15, 70, 90);
    for i in 0..6u32 {
        sim.mobs.push(Mob::new(0x5000_0500 + i, Pos::new(open.x - 400.0 * i as f32, 0.0, open.z), 4, 60, 2));
    }
    sim.scan_radius = Some(4000.0);
    sim.hunting_grounds = vec![closed, next_to, open];
    let mut brain = Brain::new(43);
    sim.run(&mut brain, &cfg(), 300.0, 0.5);
    assert!(brain.stats.kills >= 3, "{:?} ; en {:?}", brain.stats, sim.me.pos);
    assert_eq!(brain.stats.relocations, 2, "un essai sans chemin, puis le bon terrain");
}

/// Test 3 — Combat : le bot détecte un monstre, s'en approche, l'attaque, le tue et ramasse le butin.
#[test]
fn combat_detecte_attaque_tue_et_ramasse() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    sim.mobs.push(Mob::new(0x5000_0001, Pos::new(1500.0, 0.0, 0.0), 3, 60, 4));
    let mut brain = Brain::new(2);
    sim.run(&mut brain, &cfg(), 40.0, 0.5);
    assert!(!sim.mobs[0].alive, "monstre tué ; trace : {:?}", sim.trace);
    assert_eq!(brain.stats.kills, 1);
    assert_eq!(sim.picked, 1, "butin ramassé ; trace : {:?} ; actions {:?} ; objets {:?} ; pos {:?}", sim.trace, sim.actions, sim.items, sim.me.pos);
    assert!(sim.states.contains(&BotState::Combat) && sim.states.contains(&BotState::Looting), "{:?}", sim.states);
    assert!(sim.actions.get("attack").copied().unwrap_or(0) >= 1);
}

/// Test 3 bis — Riposte : attaqué pendant qu'il explore, le bot se retourne contre l'agresseur.
#[test]
fn riposte_a_une_attaque() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    let mut mob = Mob::new(0x5000_0002, Pos::new(300.0, 0.0, 0.0), 30, 40, 3);
    mob.aggro.push(1);
    sim.mobs.push(mob);
    let mut brain = Brain::new(3);
    // Niveau 30 : hors fenêtre de cible, mais il nous frappe.
    sim.run(&mut brain, &cfg(), 20.0, 0.5);
    assert!(!sim.mobs[0].alive, "agresseur abattu ; trace : {:?}", sim.trace);
}

/// Test 4 — Autonomie : plusieurs cycles d'IA avec des monstres qui réapparaissent ; aucun état ne dure
/// anormalement et le bot alterne exploration, combat, butin, repos.
#[test]
fn autonomie_sur_la_duree() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    sim.respawn_secs = Some(20.0);
    for i in 0..6u32 {
        let angle = i as f64;
        sim.mobs.push(Mob::new(0x5000_0010 + i, Pos::new((2000.0 * angle.cos()) as f32, 0.0, (2000.0 * angle.sin()) as f32), 3, 60, 6));
    }
    // Expérience de la courbe de Webzen (64 bits) : chaque victoire dépasse 2³² points cumulés en deux coups.
    sim.exp_per_kill = 2_500_000_000;
    sim.me.exp_next = 10_000_000_000;
    let mut brain = Brain::new(4);
    sim.run(&mut brain, &cfg(), 900.0, 0.5);
    assert!(brain.stats.kills >= 5, "{:?} ; trace : {:?}", brain.stats, sim.trace);
    // La dernière victoire peut tomber après le dernier tour de pensée : au plus une d'écart.
    let seen = brain.stats.exp_gained;
    assert!(seen > u32::MAX as u64 && sim.me.exp_total - seen <= sim.exp_per_kill, "expérience vue {seen}, cumul {}", sim.me.exp_total);
    assert!(brain.stats.level_ups >= 1 && brain.stats.level_ups as i32 <= sim.me.level - 3, "{:?}, niveau {}", brain.stats, sim.me.level);
    assert!(sim.states.contains(&BotState::Exploring) && sim.states.contains(&BotState::Combat), "{:?}", sim.states);
    for (state, stay) in &sim.max_state_stay {
        let limit = match state {
            BotState::Recovering => 300.0,
            BotState::Dead | BotState::Resurrecting => 30.0,
            _ => 120.0,
        };
        assert!(*stay <= limit, "état {state} tenu {stay:.0} s ; trace : {:?}", sim.trace);
    }
    assert!(sim.actions.get("equip").copied().unwrap_or(0) >= 1, "vérification d'équipement périodique");
}

/// Test 5 — Compagnon : suit le joueur, reste sur ordre, revient sur ordre, défend le maître.
#[test]
fn compagnon_suit_et_repond_aux_commandes() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    let mut brain = Brain::new(5);
    let cfg = cfg();
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.master = Some(PlayerView { id: 42, name: "Maitre".into(), pos: Pos::new(4000.0, 0.0, 0.0), level: 10, ..Default::default() });
    sim.run(&mut brain, &cfg, 15.0, 0.5);
    let d = sim.me.pos.dist2d(sim.master.as_ref().unwrap().pos);
    assert!(d <= 450.0, "à portée de suivi : {d:.0} ; trace : {:?}", sim.trace);
    // Le maître s'éloigne : le compagnon suit.
    sim.master.as_mut().unwrap().pos = Pos::new(4000.0, 0.0, 3000.0);
    sim.run(&mut brain, &cfg, 15.0, 0.5);
    assert!(sim.me.pos.dist2d(Pos::new(4000.0, 0.0, 3000.0)) <= 450.0, "{:?}", sim.me.pos);
    // « stay » : le maître repart, le compagnon ne bouge pas.
    let reply = brain.command(&Command::Stay, sim.me.pos, sim.now());
    assert!(reply.contains("reste"));
    let here = sim.me.pos;
    sim.master.as_mut().unwrap().pos = Pos::new(0.0, 0.0, 0.0);
    sim.run(&mut brain, &cfg, 10.0, 0.5);
    assert!(sim.me.pos.dist2d(here) < 10.0, "resté sur place : {:?}", sim.me.pos);
    assert!(matches!(brain.companion().unwrap().order, Order::Stay(_)));
    // « come » : il revient.
    brain.command(&Command::Come, sim.me.pos, sim.now());
    sim.run(&mut brain, &cfg, 15.0, 0.5);
    assert!(sim.me.pos.dist2d(Pos::new(0.0, 0.0, 0.0)) <= 450.0, "{:?}", sim.me.pos);
    // Un monstre attaque le maître : en défense, le compagnon l'abat.
    let mut mob = Mob::new(0x5000_0020, Pos::new(300.0, 0.0, 300.0), 10, 60, 2);
    mob.aggro.push(42);
    sim.mobs.push(mob);
    sim.run(&mut brain, &cfg, 20.0, 0.5);
    assert!(!sim.mobs[0].alive, "défense du maître ; trace : {:?}", sim.trace);
    assert!(brain.status_line().contains("compagnon de Maitre"));
}

/// Mort et résurrection : un monstre trop fort tue le bot ; il demande sa résurrection après le délai, revit au
/// point d'ancrage et reprend son activité.
#[test]
fn mort_resurrection_et_reprise() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    sim.me.hp_potions = 0;
    let mut boss = Mob::new(0x5000_0030, Pos::new(200.0, 0.0, 0.0), 3, 100_000, 40);
    boss.aggro.push(1);
    sim.mobs.push(boss);
    let cfg = BotConfig { resurrect_delay_secs: 5, flee_hp_pct: 0.0, ..cfg() };
    let mut brain = Brain::new(6);
    sim.run(&mut brain, &cfg, 60.0, 0.5);
    assert!(brain.stats.deaths >= 1, "trace : {:?}", sim.trace);
    assert!(sim.resurrections >= 1, "résurrection demandée et obtenue ; trace : {:?}", sim.trace);
    assert!(!brain.state.is_dead(), "activité reprise : {} ; trace : {:?}", brain.state, sim.trace);
}

/// Fuite : à bout de PV face à plusieurs agresseurs, le bot décroche, se met hors de portée et se repose.
#[test]
fn fuite_devant_le_surnombre() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    sim.me.home = Pos::new(-6000.0, 0.0, 0.0);
    sim.me.hp = 30;
    for i in 0..3u32 {
        let mut m = Mob::new(0x5000_0040 + i, Pos::new(600.0 + 100.0 * i as f32, 0.0, 0.0), 3, 500, 5);
        m.aggro.push(1);
        sim.mobs.push(m);
    }
    let mut brain = Brain::new(8);
    sim.run(&mut brain, &cfg(), 60.0, 0.5);
    assert!(brain.stats.flees >= 1, "trace : {:?}", sim.trace);
    assert!(sim.states.contains(&BotState::Fleeing) && sim.states.contains(&BotState::Recovering), "{:?} ; trace : {:?}", sim.states, sim.trace);
    assert!(!sim.me.dead, "survécu ; trace : {:?}", sim.trace);
}

/// Potions : blessé en combat avec des potions en poche, le bot en boit.
#[test]
fn potions_en_combat() {
    let mut sim = Sim::new(warrior(1, Pos::new(0.0, 0.0, 0.0)));
    sim.me.hp_potions = 3;
    sim.me.hp = 40;
    let mut m = Mob::new(0x5000_0050, Pos::new(200.0, 0.0, 0.0), 3, 400, 8);
    m.aggro.push(1);
    sim.mobs.push(m);
    let mut brain = Brain::new(9);
    sim.run(&mut brain, &cfg(), 30.0, 0.5);
    assert!(sim.potions_drunk >= 1, "trace : {:?}", sim.trace);
}

/// Charge : 100 cerveaux pensent 1000 tours chacun ; mesure indicative du coût du moteur seul (hors serveur).
#[test]
fn cout_de_cent_cerveaux() {
    let cfg = cfg();
    let mut sims: Vec<(Sim, Brain)> = (0..100u32)
        .map(|i| {
            let mut sim = Sim::new(warrior(i + 1, Pos::new(i as f32 * 50.0, 0.0, 0.0)));
            sim.respawn_secs = Some(10.0);
            sim.mobs.push(Mob::new(0x5000_1000 + i, Pos::new(i as f32 * 50.0 + 800.0, 0.0, 300.0), 3, 60, 4));
            (sim, Brain::new(100 + i as u64))
        })
        .collect();
    let started = std::time::Instant::now();
    let mut thoughts = 0u64;
    for _ in 0..1000 {
        for (sim, brain) in &mut sims {
            let actions = {
                let p = sim.perceive();
                brain.think(&p, &cfg)
            };
            sim.apply(&actions);
            sim.step(0.5);
            thoughts += 1;
        }
    }
    let took = started.elapsed();
    let per = took.as_secs_f64() * 1e6 / thoughts as f64;
    println!("moteur : {thoughts} pensées en {took:?}, {per:.2} µs par pensée (débogage, monde simulé compris)");
    assert!(per < 2000.0, "une pensée coûte {per:.0} µs");
    assert!(sims.iter().map(|(_, b)| b.stats.kills as u64).sum::<u64>() > 100);
}

/// Un bot de niveau 20 près d'un village peuplé de monstres de niveau 3 (hors de sa fenêtre) : un monde où il ne
/// trouve rien à sa mesure, et un terrain de son niveau proposé à 24 000 unités.
fn monde_sans_proie_a_sa_mesure(ground: Pos) -> Sim {
    let mut me = warrior(1, Pos::new(0.0, 0.0, 0.0));
    me.level = 20;
    me.hp = 900;
    me.hp_max = 900;
    let mut sim = Sim::new(me);
    sim.scan_radius = Some(4000.0);
    for i in 0..4 {
        sim.mobs.push(Mob::new(0x5000_0100 + i, Pos::new(800.0 * i as f32 - 1200.0, 0.0, 1500.0), 3, 40, 2));
    }
    for i in 0..6 {
        let a = i as f32 * 1.05;
        sim.mobs.push(Mob::new(0x5000_0200 + i, Pos::new(ground.x + 900.0 * a.cos(), 0.0, ground.z + 900.0 * a.sin()), 19 + (i as i32 % 3), 60, 3));
    }
    sim.hunting_grounds = vec![ground];
    sim
}

/// Terrains de chasse : sans proie à sa mesure, le bot part vers le terrain de son niveau, y arrive, en fait son
/// centre de chasse et y tue des monstres de sa fenêtre.
#[test]
fn voyage_vers_un_terrain_de_son_niveau() {
    let ground = Pos::new(24_000.0, 0.0, 0.0);
    let mut sim = monde_sans_proie_a_sa_mesure(ground);
    let mut brain = Brain::new(11);
    sim.run(&mut brain, &cfg(), 600.0, 0.5);
    assert!(brain.stats.relocations >= 1, "départ vers le terrain : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert!(sim.mobs[..4].iter().all(|m| m.alive), "les monstres de niveau 3 du village sont laissés");
    let killed_there = sim.mobs[4..].iter().filter(|m| !m.alive || m.died_at.is_some()).count();
    assert!(killed_there >= 1 || brain.stats.kills >= 1, "victoires sur le terrain : {:?}", brain.stats);
    assert!(brain.camp().is_some_and(|c| c.dist2d(ground) <= 4000.0), "centre de chasse sur le terrain : {:?}", brain.camp());
    assert_eq!(sim.blocked_steps, 0);
}

/// Terrains de chasse : un terrain enclos (aucun chemin) est abandonné après trois étapes manquées, et le bot reprend
/// sa chasse sans rester bloqué.
#[test]
fn terrain_inaccessible_abandonne() {
    let ground = Pos::new(24_000.0, 0.0, 0.0);
    let mut sim = monde_sans_proie_a_sa_mesure(ground);
    // Enceinte fermée autour du terrain (cases de 400 unités : 24 000 → case 60).
    sim.terrain.wall_x(54, -6, 6);
    sim.terrain.wall_x(66, -6, 6);
    sim.terrain.wall_z(-6, 54, 66);
    sim.terrain.wall_z(6, 54, 66);
    let mut brain = Brain::new(12);
    sim.run(&mut brain, &cfg(), 400.0, 0.5);
    assert!(brain.stats.relocations >= 1, "départ vers le terrain : {:?}", brain.stats);
    assert!(brain.travel().is_none(), "terrain abandonné ; trace : {:?}", sim.trace);
    assert_eq!(sim.blocked_steps, 0, "aucun mur traversé");
    assert!(sim.me.pos.dist2d(ground) > 4000.0, "le bot n'est pas entré dans l'enceinte");
}

/// Terrains de chasse désactivés (`ArchBot.HuntingGrounds = 0`) : le bot reste autour de son point d'ancrage.
#[test]
fn terrains_de_chasse_desactives() {
    let ground = Pos::new(24_000.0, 0.0, 0.0);
    let mut sim = monde_sans_proie_a_sa_mesure(ground);
    let mut brain = Brain::new(13);
    let cfg = BotConfig { hunting_grounds: false, ..cfg() };
    sim.run(&mut brain, &cfg, 300.0, 0.5);
    assert_eq!(brain.stats.relocations, 0);
    assert!(sim.me.pos.dist2d(Pos::new(0.0, 0.0, 0.0)) <= 3000.0 * 6.0 + 500.0, "reste près de son ancrage : {:?}", sim.me.pos);
}

/// Un bot de niveau 3 qui chasse près de chez lui (monstres qui réapparaissent), un marchand à 12 000 unités.
fn monde_avec_marchand() -> Sim {
    let mut me = warrior(1, Pos::new(0.0, 0.0, 0.0));
    me.money = 1000;
    me.free_slots = 20;
    let mut sim = Sim::new(me);
    sim.scan_radius = Some(4000.0);
    sim.respawn_secs = Some(15.0);
    for i in 0..4 {
        sim.mobs.push(Mob::new(0x5000_0300 + i, Pos::new(1500.0 + 300.0 * i as f32, 0.0, 800.0), 3, 40, 2));
    }
    sim.merchant = Some(MerchantView { pos: Pos::new(-12_000.0, 0.0, 0.0), potion_price: 10, ammo_price: None });
    sim
}

/// Marchand : presque plus de potions, le bot va en racheter, puis retourne chasser sur son terrain.
#[test]
fn marchand_rachete_les_potions_et_retourne_chasser() {
    let mut sim = monde_avec_marchand();
    sim.me.hp_potions = 20;
    let mut brain = Brain::new(21);
    // D'abord la chasse : un terrain de chasse près d'ici.
    sim.run(&mut brain, &cfg(), 60.0, 0.5);
    let camp = brain.camp().expect("terrain de chasse trouvé");
    assert_eq!(sim.shops, 0, "pas de course avec 20 potions");
    // Potions presque épuisées.
    sim.me.hp_potions = 2;
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(sim.shops >= 1, "passage chez le marchand : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!(brain.stats.shop_visits, sim.shops, "chaque passage demandé est fait à portée");
    assert!(sim.me.hp_potions >= 15, "potions rachetées : {}", sim.me.hp_potions);
    let kills_after = brain.stats.kills;
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(brain.stats.kills > kills_after, "chasse reprise après la course : {:?}", brain.stats);
    assert!(sim.me.pos.dist2d(camp) <= 6000.0, "de retour sur son terrain {camp:?} : {:?}", sim.me.pos);
    assert_eq!(sim.blocked_steps, 0);
}

/// Compagnon : potions presque épuisées. Maître loin de toute boutique : pas de course. Maître en ville près d'un
/// marchand : le compagnon y passe, rachète ses potions et revient le suivre. Maître qui s'en va pendant la course :
/// course abandonnée, le compagnon le suit. `CompanionErrands = 0` : jamais de course.
#[test]
fn compagnon_fait_ses_courses_pres_de_son_maitre() {
    let compagnon = || {
        let mut me = warrior(1, Pos::new(0.0, 0.0, 0.0));
        me.money = 1000;
        me.free_slots = 20;
        me.hp_potions = 2;
        let mut sim = Sim::new(me);
        sim.merchant = Some(MerchantView { pos: Pos::new(2000.0, 0.0, 0.0), potion_price: 10, ammo_price: None });
        sim.master = Some(PlayerView { id: 42, name: "Maitre".into(), pos: Pos::new(-6000.0, 0.0, 0.0), level: 10, ..Default::default() });
        sim
    };
    let mut sim = compagnon();
    let mut brain = Brain::new(40);
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &cfg(), 30.0, 0.5);
    assert_eq!(sim.shops, 0, "boutique à 8000 du maître : pas de course ; trace : {:?}", sim.trace);
    // Maître en ville, à 1000 de la boutique.
    sim.master.as_mut().unwrap().pos = Pos::new(1000.0, 0.0, 0.0);
    sim.run(&mut brain, &cfg(), 90.0, 0.5);
    assert_eq!(sim.shops, 1, "un passage chez le marchand ; trace : {:?}", sim.trace);
    assert_eq!(brain.stats.shop_visits, 1);
    assert!(sim.me.hp_potions >= 15, "potions rachetées : {}", sim.me.hp_potions);
    assert!(sim.me.pos.dist2d(Pos::new(1000.0, 0.0, 0.0)) <= 450.0, "revenu suivre son maître : {:?}", sim.me.pos);
    assert!(brain.errand().is_none());

    // Le maître s'en va pendant la course.
    let mut sim = compagnon();
    sim.master.as_mut().unwrap().pos = Pos::new(-500.0, 0.0, 0.0);
    sim.merchant = Some(MerchantView { pos: Pos::new(2500.0, 0.0, 0.0), potion_price: 10, ammo_price: None });
    let mut brain = Brain::new(41);
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &cfg(), 2.0, 0.5);
    assert!(brain.errand().is_some(), "course commencée ; trace : {:?}", sim.trace);
    sim.master.as_mut().unwrap().pos = Pos::new(-7000.0, 0.0, 0.0);
    sim.run(&mut brain, &cfg(), 60.0, 0.5);
    assert_eq!(sim.shops, 0, "course abandonnée ; trace : {:?}", sim.trace);
    assert!(sim.me.pos.dist2d(Pos::new(-7000.0, 0.0, 0.0)) <= 450.0, "suit son maître : {:?}", sim.me.pos);

    // Équipement usé, potions en nombre : le réparateur proche du maître, puis le suivi.
    let mut sim = compagnon();
    sim.me.hp_potions = 20;
    sim.me.gear_condition = 0.1;
    sim.me.repair_cost = 100;
    sim.repairer = Some(Pos::new(2000.0, 0.0, 0.0));
    sim.master.as_mut().unwrap().pos = Pos::new(1000.0, 0.0, 0.0);
    let mut brain = Brain::new(43);
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &cfg(), 60.0, 0.5);
    assert_eq!((sim.repairs, sim.shops), (1, 0), "une réparation, pas d'achat ; trace : {:?}", sim.trace);
    assert!(sim.me.pos.dist2d(Pos::new(1000.0, 0.0, 0.0)) <= 450.0, "revenu suivre son maître : {:?}", sim.me.pos);

    // Une pièce meilleure en vente près du maître : potions d'abord, puis l'achat, une fois ; portée, et le suivi reprend.
    let achat = |cost: u64, shop_x: f32, c: BotConfig| {
        let mut sim = compagnon();
        sim.gear_shop = Some(GearOffer { at: Pos::new(shop_x, 0.0, 500.0), cost });
        sim.master.as_mut().unwrap().pos = Pos::new(1000.0, 0.0, 0.0);
        let mut brain = Brain::new(44);
        brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
        sim.run(&mut brain, &c, 120.0, 0.5);
        assert!(sim.me.pos.dist2d(Pos::new(1000.0, 0.0, 0.0)) <= 450.0, "auprès de son maître : {:?}", sim.me.pos);
        (sim.shops, sim.gear_bought, sim.actions.get("gear_buy").copied().unwrap_or(0), sim.actions.get("equip").copied().unwrap_or(0))
    };
    let (shops, bought, visits, equips) = achat(400, 2500.0, cfg());
    assert_eq!((shops, bought, visits), (1, 1, 1));
    assert!(equips >= 1);
    // Trop chère, trop loin du maître, ou réglage désactivé : les potions seulement.
    assert_eq!(achat(1_000_000, 2500.0, cfg()).2, 0, "trop chère");
    assert_eq!(achat(400, 5000.0, cfg()).2, 0, "à 4000 du maître");
    let (shops, _, visits, _) = achat(400, 2500.0, BotConfig { companion_buy_gear: false, ..cfg() });
    assert_eq!((shops, visits), (1, 0), "CompanionBuyGear = 0");
    // `BuyGear` ne règle que les bots autonomes.
    assert_eq!(achat(400, 2500.0, BotConfig { buy_gear: false, ..cfg() }).1, 1);

    // Réglage désactivé.
    let mut sim = compagnon();
    sim.master.as_mut().unwrap().pos = Pos::new(1000.0, 0.0, 0.0);
    let mut brain = Brain::new(42);
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &BotConfig { companion_errands: false, ..cfg() }, 60.0, 0.5);
    assert_eq!(sim.shops, 0);
}

/// Parchemins de voyage : marchand à 40 000 unités, près du village ; le bot lit un aller-retour, achète, revient à
/// son terrain par le retour de l'aller-retour et y chasse. Sans parchemin, ou `TravelScrolls` à 0, il marche.
#[test]
fn parchemin_aller_retour_pour_une_course_lointaine() {
    let monde = |town: u32, roundtrip: u32| {
        let mut sim = monde_avec_marchand();
        sim.merchant = Some(MerchantView { pos: Pos::new(-40_000.0, 0.0, 0.0), potion_price: 10, ammo_price: None });
        sim.village = Some(Pos::new(-39_000.0, 0.0, 500.0));
        sim.town_scrolls = town;
        sim.roundtrip_scrolls = roundtrip;
        sim.me.hp_potions = 20;
        sim
    };
    let mut sim = monde(2, 1);
    let mut brain = Brain::new(25);
    sim.run(&mut brain, &cfg(), 60.0, 0.5);
    let camp = brain.camp().expect("terrain de chasse trouvé");
    sim.me.hp_potions = 2;
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(sim.shops >= 1, "passage chez le marchand : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!((sim.scroll_reads, sim.roundtrip_scrolls, sim.town_scrolls), (1, 0, 2), "un aller-retour lu, pas de retour simple");
    assert_eq!(sim.scroll_backs, 1, "retour au terrain par l'aller-retour : {:?}", brain.stats);
    assert_eq!(brain.stats.scroll_trips, 2);
    let kills = brain.stats.kills;
    sim.run(&mut brain, &cfg(), 120.0, 0.5);
    assert!(brain.stats.kills > kills, "chasse reprise : {:?}", brain.stats);
    assert!(sim.me.pos.dist2d(camp) <= 6000.0, "de retour sur son terrain {camp:?} : {:?}", sim.me.pos);
    assert!(brain.status_line().contains("2 par parchemin"));

    // Seulement des retours au village : un lu à l'aller, retour à pied.
    let mut sim = monde(1, 0);
    let mut brain = Brain::new(26);
    sim.run(&mut brain, &cfg(), 60.0, 0.5);
    sim.me.hp_potions = 2;
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(sim.shops >= 1, "passage chez le marchand : {:?}", brain.stats);
    assert_eq!((sim.scroll_reads, sim.town_scrolls, sim.scroll_backs), (1, 0, 0));

    // Option désactivée : aucun parchemin lu.
    let mut sim = monde(2, 1);
    let mut brain = Brain::new(27);
    let off = BotConfig { travel_scrolls: false, ..cfg() };
    sim.run(&mut brain, &off, 60.0, 0.5);
    sim.me.hp_potions = 2;
    sim.run(&mut brain, &off, 240.0, 0.5);
    assert_eq!(sim.scroll_reads, 0);
}

/// Marchand : sac presque plein d'objets sans usage, le bot va les vendre (potions en stock suffisant).
#[test]
fn marchand_sac_plein_vendu() {
    let mut sim = monde_avec_marchand();
    sim.me.hp_potions = 20;
    sim.me.free_slots = 1;
    sim.me.junk_items = 6;
    let mut brain = Brain::new(22);
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(sim.shops >= 1, "passage chez le marchand : {:?}", brain.stats);
    assert_eq!(sim.me.junk_items, 0);
    assert!(sim.me.money >= 1060, "butin vendu : {}", sim.me.money);
}

/// Marchand : sans argent pour cinq potions et sans butin à vendre, pas de course ; option désactivée, pas de course.
#[test]
fn marchand_pas_de_course_inutile() {
    let mut sim = monde_avec_marchand();
    sim.me.hp_potions = 0;
    sim.me.money = 30;
    let mut brain = Brain::new(23);
    sim.run(&mut brain, &cfg(), 120.0, 0.5);
    assert_eq!(brain.stats.shop_visits, 0);
    assert!(brain.errand().is_none());

    let mut sim = monde_avec_marchand();
    sim.me.hp_potions = 0;
    let mut brain = Brain::new(24);
    let off = BotConfig { shopping: false, ..cfg() };
    sim.run(&mut brain, &off, 120.0, 0.5);
    assert_eq!(brain.stats.shop_visits, 0);
}

/// Compétences de soutien d'un lanceur de sorts : soin et renforcement « sur un ami », renforcement sur soi.
fn soutien() -> Vec<SkillView> {
    vec![
        SkillView { id: 1, tid: 501, name: "Soin".into(), level: 3, heals: true, on_friend: true, range: 600.0, cost_mp: 10, cast_ms: 1000, ..Default::default() },
        SkillView { id: 2, tid: 502, name: "Bénédiction".into(), level: 2, buff: true, on_friend: true, range: 600.0, cost_mp: 10, cast_ms: 1000, duration_ms: 30_000, ..Default::default() },
        SkillView { id: 3, tid: 503, name: "Armure".into(), level: 1, buff: true, on_self: true, cost_mp: 10, cast_ms: 1000, duration_ms: 20_000, ..Default::default() },
    ]
}

fn lanceur() -> SelfView {
    SelfView { class: ClassKind::Caster, mp: 500, mp_max: 500, attack_range: 600.0, ..warrior(1, Pos::new(0.0, 0.0, 0.0)) }
}

/// Soutien du maître : un compagnon lanceur de sorts rejoint son maître blessé, le soigne, lui donne son
/// renforcement et entretient le sien, sans relancer un effet encore actif ni interrompre ses incantations.
#[test]
fn compagnon_soigne_et_renforce_son_maitre() {
    let mut sim = Sim::new(lanceur());
    sim.skills = soutien();
    sim.master = Some(PlayerView { id: 42, name: "Maitre".into(), pos: Pos::new(2000.0, 0.0, 0.0), level: 10, hp: 30, hp_max: 100, ..Default::default() });
    let mut brain = Brain::new(30);
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &cfg(), 40.0, 0.5);
    let m = sim.master.as_ref().unwrap();
    assert!(m.hp >= 60, "maître soigné : {} PV ; trace : {:?}", m.hp, sim.trace);
    assert!(sim.master_heals >= 1 && brain.stats.ally_heals >= 1);
    assert!((1..=2).contains(&sim.master_buffs), "renforcement du maître, pas relancé tant qu'il dure : {}", sim.master_buffs);
    assert!(sim.effects.iter().any(|e| e.0 == 503 && e.1 == 1 && e.2 > sim.t), "son propre renforcement entretenu");
    assert_eq!(sim.interrupted, 0, "aucune incantation interrompue par un déplacement");
    assert!(brain.status_line().contains("soin(s) d'allié"));
}

/// Renforcement sur soi d'un bot autonome : relancé à chaque fin d'effet pendant qu'il explore, pas avant ; rien
/// avec `ArchBot.Buffs = 0`.
#[test]
fn renforcement_relance_a_expiration() {
    let mut sim = Sim::new(lanceur());
    sim.skills = vec![soutien().remove(2)];
    let mut brain = Brain::new(31);
    sim.run(&mut brain, &cfg(), 70.0, 0.5);
    // Effet de 20 s, incantation de 1 s : 4 lancements en 70 s (à 0, ~21, ~42, ~63 s).
    assert!((3..=4).contains(&brain.stats.buffs), "lancements : {} ; trace : {:?}", brain.stats.buffs, sim.trace);
    assert_eq!(sim.interrupted, 0);
    assert!(sim.states.contains(&BotState::Exploring), "il explore entre deux lancements");

    let mut sim = Sim::new(lanceur());
    sim.skills = vec![soutien().remove(2)];
    let mut brain = Brain::new(31);
    sim.run(&mut brain, &BotConfig { buffs: false, ..cfg() }, 30.0, 0.5);
    assert_eq!(brain.stats.buffs, 0);
}

/// `ArchBot.HealAllies = 0` : le maître blessé n'est ni soigné ni renforcé ; le bot garde son propre renforcement.
#[test]
fn soutien_des_allies_desactive() {
    let mut sim = Sim::new(lanceur());
    sim.skills = soutien();
    sim.master = Some(PlayerView { id: 42, name: "Maitre".into(), pos: Pos::new(200.0, 0.0, 0.0), level: 10, hp: 30, hp_max: 100, ..Default::default() });
    let mut brain = Brain::new(32);
    brain.hire(42, "Maitre", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &BotConfig { heal_allies: false, ..cfg() }, 20.0, 0.5);
    assert_eq!((sim.master_heals, sim.master_buffs), (0, 0));
    assert_eq!(sim.master.as_ref().unwrap().hp, 30);
    assert!(brain.stats.buffs >= 1, "renforcement sur soi gardé");
}

/// Réparation : l'équipement s'use en chassant ; sous 20 %, le bot va chez le réparateur, paie, puis retourne chasser.
#[test]
fn reparation_puis_retour_a_la_chasse() {
    let mut sim = monde_avec_marchand();
    sim.me.hp_potions = 20;
    sim.repairer = Some(Pos::new(-10_000.0, 0.0, 2000.0));
    sim.wear_per_hit = 0.02;
    let mut brain = Brain::new(25);
    sim.run(&mut brain, &cfg(), 400.0, 0.5);
    assert!(sim.repairs >= 1, "réparation faite : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!(brain.stats.repairs, sim.repairs, "chaque passage demandé est fait à portée");
    assert!(sim.me.money < 1000, "réparation payée : {}", sim.me.money);
    let camp = brain.camp().expect("terrain de chasse");
    let kills_after = brain.stats.kills;
    sim.run(&mut brain, &cfg(), 200.0, 0.5);
    assert!(brain.stats.kills > kills_after, "chasse reprise : {:?}", brain.stats);
    assert!(sim.me.pos.dist2d(camp) <= 6000.0, "de retour sur son terrain : {:?}", sim.me.pos);
    assert_eq!(brain.stats.shop_visits, 0, "pas de course chez le marchand sans besoin");
    assert!(brain.status_line().contains("chez le réparateur"));
}

/// Réparation : pas de course sans de quoi payer, sac plein, ou option désactivée ; équipement encore bon, pas de course.
#[test]
fn reparation_pas_de_course_inutile() {
    let cases: [(&str, f64, u64, u32, BotConfig); 4] = [
        ("équipement encore bon", 0.5, 1000, 20, cfg()),
        ("pas de quoi payer", 0.1, 100, 20, cfg()),
        ("sac plein", 0.1, 1000, 0, cfg()),
        ("option désactivée", 0.1, 1000, 20, BotConfig { repairs: false, ..cfg() }),
    ];
    for (why, condition, money, free, c) in cases {
        let mut sim = monde_avec_marchand();
        sim.me.hp_potions = 20;
        sim.repairer = Some(Pos::new(-10_000.0, 0.0, 2000.0));
        sim.me.gear_condition = condition;
        sim.me.repair_cost = 900;
        sim.me.money = money;
        sim.me.free_slots = free;
        let mut brain = Brain::new(26);
        sim.run(&mut brain, &c, 120.0, 0.5);
        assert_eq!(brain.stats.repairs, 0, "{why}");
        assert!(brain.errand_kind() != Some(Errand::Repair), "{why}");
    }
}

/// Monde aux portails : un village sans proie à la mesure du bot, aucun terrain de chasse à pied, un portail à 3000
/// unités qui mène à 80 000 unités, près d'un terrain peuplé.
fn monde_aux_portails() -> Sim {
    let mut me = warrior(1, Pos::new(0.0, 0.0, 0.0));
    me.money = 500;
    me.hp_potions = 20;
    let mut sim = Sim::new(me);
    sim.scan_radius = Some(4000.0);
    sim.respawn_secs = Some(15.0);
    for i in 0..4 {
        sim.mobs.push(Mob::new(0x5000_0400 + i, Pos::new(82_000.0 + 300.0 * i as f32, 0.0, 1000.0), 3, 40, 2));
    }
    sim.portal_routes = vec![PortalRoute { id: 7, depart: Pos::new(3000.0, 0.0, 0.0), landing: Pos::new(80_000.0, 0.0, 0.0), ground: Pos::new(82_000.0, 0.0, 1000.0), fee: 100, ..Default::default() }];
    sim
}

/// Portail : aucun terrain de chasse à pied, le bot marche au portail, paie le trajet, arrive, rejoint le terrain et
/// y chasse.
#[test]
fn portail_vers_un_terrain_lointain() {
    let mut sim = monde_aux_portails();
    let mut brain = Brain::new(40);
    sim.run(&mut brain, &cfg(), 400.0, 0.5);
    assert_eq!(sim.portal_trips, 1, "un seul trajet : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!(brain.stats.portal_trips, 1);
    assert_eq!(sim.me.money, 400, "trajet payé");
    assert!(brain.stats.kills >= 2, "chasse sur le terrain : {:?}", brain.stats);
    assert!(sim.me.pos.dist2d(Pos::new(82_000.0, 0.0, 1000.0)) <= 6000.0, "sur le terrain : {:?}", sim.me.pos);
    assert!(brain.status_line().contains("1 trajet(s) en portail"));
}

/// Deux portails : le bot prend le premier, marche de l'arrivée au second, le prend, rejoint le terrain et y chasse ;
/// sans de quoi payer tout l'itinéraire (taxe comprise), il ne part pas.
#[test]
fn portails_enchaines() {
    let deux = || {
        let mut sim = monde_aux_portails();
        sim.mobs.clear();
        for i in 0..4 {
            sim.mobs.push(Mob::new(0x5000_0600 + i, Pos::new(202_000.0 + 300.0 * i as f32, 0.0, 1000.0), 3, 40, 2));
        }
        let hops = [
            PortalHop { id: 7, depart: Pos::new(3000.0, 0.0, 0.0), landing: Pos::new(80_000.0, 0.0, 0.0), fee: 100 },
            PortalHop { id: 9, depart: Pos::new(81_500.0, 0.0, 500.0), landing: Pos::new(200_000.0, 0.0, 0.0), fee: 150 },
        ];
        sim.portal_routes = vec![PortalRoute::chain(&hops, Pos::new(202_000.0, 0.0, 1000.0)).unwrap()];
        sim
    };
    let mut sim = deux();
    let mut brain = Brain::new(43);
    sim.run(&mut brain, &cfg(), 400.0, 0.5);
    assert_eq!(sim.portal_trips, 2, "deux trajets : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!(brain.stats.portal_trips, 2);
    assert_eq!(sim.me.money, 250, "les deux trajets payés");
    assert!(brain.stats.kills >= 2, "chasse sur le terrain : {:?}", brain.stats);
    assert!(sim.me.pos.dist2d(Pos::new(202_000.0, 0.0, 1000.0)) <= 6000.0, "sur le terrain : {:?}", sim.me.pos);

    let mut sim = deux();
    sim.me.money = 300;
    let mut brain = Brain::new(44);
    sim.run(&mut brain, &cfg(), 200.0, 0.5);
    assert_eq!(sim.portal_trips, 0, "250 pièces + 30 % de marge > 300");
}

/// Portail : un terrain à pied bien plus proche que l'itinéraire est préféré ; pas de trajet sans de quoi le payer, ni
/// avec `ArchBot.Portals = 0`.
#[test]
fn portail_seulement_quand_il_le_faut() {
    let mut sim = monde_aux_portails();
    sim.hunting_grounds = vec![Pos::new(-9000.0, 0.0, 0.0)];
    for i in 0..4 {
        sim.mobs.push(Mob::new(0x5000_0500 + i, Pos::new(-9000.0 + 300.0 * i as f32, 0.0, 500.0), 3, 40, 2));
    }
    let mut brain = Brain::new(41);
    sim.run(&mut brain, &cfg(), 200.0, 0.5);
    assert_eq!(sim.portal_trips, 0);
    assert!(brain.stats.relocations >= 1 && brain.portal().is_none() && brain.stats.kills >= 2, "voyage à pied et chasse : {:?}", brain.stats);

    for (why, money, c) in [("pas de quoi payer", 50, cfg()), ("option désactivée", 500, BotConfig { portals: false, ..cfg() })] {
        let mut sim = monde_aux_portails();
        sim.me.money = money;
        let mut brain = Brain::new(42);
        sim.run(&mut brain, &c, 200.0, 0.5);
        assert_eq!(sim.portal_trips, 0, "{why}");
        assert!(brain.portal().is_none(), "{why}");
    }
}

/// Portail en panne (trajet refusé par le serveur) : le terrain visé est écarté dix minutes, pas d'essais en boucle.
#[test]
fn portail_refuse_terrain_ecarte() {
    let mut sim = monde_aux_portails();
    sim.portals_broken = true;
    let mut brain = Brain::new(43);
    sim.run(&mut brain, &cfg(), 400.0, 0.5);
    assert_eq!(sim.portal_trips, 0);
    assert_eq!(sim.actions.get("portal").copied().unwrap_or(0), 1, "un seul essai en 400 s : {:?}", sim.actions);
    assert_eq!(brain.stats.portal_trips, 0);
}

/// Archer à court de flèches : plus de nouvelle proie, course chez le marchand qui en vend, flèches rachetées (le
/// stock visé, au prix), puis chasse reprise.
#[test]
fn archer_rachete_ses_fleches_et_reprend_la_chasse() {
    let mut sim = monde_avec_marchand();
    sim.me.class = ClassKind::Ranged;
    sim.me.attack_range = 800.0;
    sim.me.hp_potions = 20;
    sim.me.ammo = Some(0);
    sim.merchant = Some(MerchantView { ammo_price: Some(1), ..sim.merchant.unwrap() });
    let mut brain = Brain::new(51);
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert_eq!(sim.shops, 1, "un passage chez le marchand : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!(sim.no_ammo_refusals, 0, "aucune proie engagée sans flèche");
    let after_shop = sim.me.ammo.unwrap();
    assert!(after_shop >= 800, "flèches rachetées : {after_shop}");
    assert!(sim.me.money <= 1000 - 800, "flèches payées : {}", sim.me.money);
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(brain.stats.kills >= 2, "chasse reprise : {:?}", brain.stats);
    assert!(sim.me.ammo.unwrap() < after_shop, "flèches tirées");
    assert_eq!(sim.blocked_steps, 0);
}

/// Munitions : pas de course avec un carquois encore garni, chez un marchand qui n'en vend pas, sans de quoi en
/// payer cent, ou avec `AmmoStock = 0` ; un guerrier (sans munitions) n'y va pas pour cela.
#[test]
fn munitions_pas_de_course_inutile() {
    let cases: [(&str, Option<u32>, Option<u64>, u64, u32); 5] = [
        ("carquois garni", Some(600), Some(1), 1000, 1000),
        ("marchand sans flèches", Some(0), None, 1000, 1000),
        ("pas de quoi payer", Some(0), Some(20), 1000, 1000),
        ("stock visé nul", Some(0), Some(1), 1000, 0),
        ("guerrier", None, Some(1), 1000, 1000),
    ];
    for (why, ammo, price, money, stock) in cases {
        let mut sim = monde_avec_marchand();
        sim.me.hp_potions = 20;
        sim.me.ammo = ammo;
        sim.me.money = money;
        sim.merchant = Some(MerchantView { ammo_price: price, ..sim.merchant.unwrap() });
        let mut brain = Brain::new(52);
        sim.run(&mut brain, &BotConfig { ammo_stock: stock, ..cfg() }, 120.0, 0.5);
        assert_eq!(sim.shops, 0, "{why} : {:?}", brain.stats);
    }
}

/// Archer sans flèche attaqué en route : il fuit au lieu de riposter pour rien, puis va racheter ses flèches.
#[test]
fn archer_sans_fleche_attaque_fuit() {
    let mut sim = monde_avec_marchand();
    sim.me.class = ClassKind::Ranged;
    sim.me.attack_range = 800.0;
    sim.me.hp_potions = 20;
    sim.me.ammo = Some(0);
    sim.merchant = Some(MerchantView { ammo_price: Some(1), ..sim.merchant.unwrap() });
    // Un monstre agressif tout près.
    let mut m = Mob::new(0x5000_0900, Pos::new(300.0, 0.0, 0.0), 3, 40, 2);
    m.aggro.push(sim.me.id);
    sim.mobs.push(m);
    let mut brain = Brain::new(53);
    sim.run(&mut brain, &cfg(), 240.0, 0.5);
    assert!(brain.stats.flees >= 1, "fuite : {:?}", brain.stats);
    assert_eq!(sim.shops, 1, "flèches rachetées ensuite : {:?} ; trace : {:?}", brain.stats, sim.trace);
}

/// Monde aux quêtes : un village (PNJ de quête à 2000 unités), des monstres ordinaires près du bot, et à 20 000 unités
/// un coin de monstres de quête.
fn monde_aux_quetes() -> Sim {
    let mut me = warrior(1, Pos::new(0.0, 0.0, 0.0));
    me.money = 1000;
    me.hp_potions = 20;
    let mut sim = Sim::new(me);
    sim.scan_radius = Some(4000.0);
    sim.respawn_secs = Some(15.0);
    for i in 0..4 {
        sim.mobs.push(Mob::new(0x5000_0300 + i, Pos::new(1500.0 + 300.0 * i as f32, 0.0, 800.0), 3, 40, 2));
    }
    let quest_mobs: Vec<EntityId> = (0..4).map(|i| 0x5000_0600 + i).collect();
    for (i, id) in quest_mobs.iter().enumerate() {
        sim.mobs.push(Mob::new(*id, Pos::new(20_000.0 + 300.0 * i as f32, 0.0, 500.0), 3, 40, 2));
    }
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    sim.quest_offer = Some(QuestOffer { id: 77, giver });
    sim.quest_template = Some(SimQuest { id: 77, need: 5, mobs: quest_mobs, turn_in: giver, area: Pos::new(20_300.0, 0.0, 500.0), ..Default::default() });
    sim
}

/// Quête : le bot la prend chez le PNJ, va chasser ce qu'elle demande, revient la rendre (récompense), puis reprend
/// la chasse.
#[test]
fn quete_prise_remplie_et_rendue() {
    let mut sim = monde_aux_quetes();
    let mut brain = Brain::new(61);
    sim.run(&mut brain, &cfg(), 900.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert_eq!(brain.stats.quests_taken, 1);
    assert_eq!(brain.stats.quests_done, 1);
    assert_eq!(sim.actions.get("quest_accept").copied(), Some(1), "pas de retour chez le PNJ pour une quête déjà prise");
    assert_eq!(sim.me.money, 1100, "récompense reçue");
    assert!(sim.quests.is_empty() && sim.quest_offer.is_none());
    assert!(brain.status_line().contains("1 quête(s) prise(s), 1 rendue(s)"));
    assert_eq!(sim.blocked_steps, 0);
}

/// Quête : pas de course de quête avec `Quests = 0`, ni avec `MaxQuests = 0` ; quête refusée par le serveur : une
/// seule tentative en dix minutes.
#[test]
fn quetes_desactivees_ou_refusees() {
    for (why, c) in [("option désactivée", BotConfig { quests: false, ..cfg() }), ("journal limité à 0", BotConfig { max_quests: 0, ..cfg() })] {
        let mut sim = monde_aux_quetes();
        let mut brain = Brain::new(62);
        sim.run(&mut brain, &c, 300.0, 0.5);
        assert!(sim.quests.is_empty(), "{why}");
        assert_eq!(sim.actions.get("quest_accept").copied().unwrap_or(0), 0, "{why}");
    }
    let mut sim = monde_aux_quetes();
    sim.quests_refused = true;
    let mut brain = Brain::new(63);
    sim.run(&mut brain, &cfg(), 500.0, 0.5);
    assert_eq!(sim.actions.get("quest_accept").copied().unwrap_or(0), 1, "une seule tentative : {:?}", sim.actions);
    assert_eq!(brain.stats.quests_taken, 0);
}

/// Quête impossible à remplir (monstres absents) : abandonnée au bout de 45 minutes, pas reprise aussitôt.
#[test]
fn quete_abandonnee_si_elle_n_avance_pas() {
    let mut sim = monde_aux_quetes();
    sim.mobs.retain(|m| !(0x5000_0600..0x5000_0700).contains(&m.id));
    let mut brain = Brain::new(64);
    sim.run(&mut brain, &cfg(), 3000.0, 1.0);
    assert_eq!(brain.stats.quests_taken, 1, "{:?}", brain.stats);
    assert_eq!(sim.quests_abandoned, 1, "{:?} ; actions : {:?}", brain.stats, sim.actions);
    assert_eq!(brain.stats.quests_abandoned, 1);
    assert!(sim.quests.is_empty());
}

/// Quête de messager : prise chez un PNJ, rendue aussitôt chez un autre, à 6000 unités.
#[test]
fn quete_de_messager_portee_a_un_autre_pnj() {
    let mut sim = monde_aux_quetes();
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    let other = Pos::new(-2000.0, 0.0, 6000.0);
    sim.quest_offer = Some(QuestOffer { id: 3, giver });
    sim.quest_template = Some(SimQuest { id: 3, turn_in: other, area: other, ..Default::default() });
    let mut brain = Brain::new(65);
    sim.run(&mut brain, &cfg(), 300.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; actions : {:?}", brain.stats, sim.actions);
    assert_eq!(brain.stats.quests_done, 1);
    assert!(sim.me.pos.dist2d(other) < 8000.0);
}

/// Bot de niveau 20 et quête de début de suite : les monstres de niveau 3 qu'elle demande sont chassés quand même
/// (les autres monstres de niveau 3 restent ignorés).
#[test]
fn quete_de_debut_de_suite_pour_un_bot_avance() {
    let mut sim = monde_aux_quetes();
    sim.me.level = 20;
    let mut brain = Brain::new(66);
    sim.run(&mut brain, &cfg(), 900.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; trace : {:?}", brain.stats, sim.trace);
    assert!(sim.mobs.iter().filter(|m| (0x5000_0300..0x5000_0400).contains(&m.id)).all(|m| m.alive), "monstres ordinaires trop faibles ignorés");
}

/// Quête de ramassage : trois objets à prendre sur un objet du monde à 9000 unités, cinq secondes chacun, puis la
/// quête est rendue.
#[test]
fn quete_de_ramassage_sur_un_objet_du_monde() {
    let mut sim = monde_aux_quetes();
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    let object = Pos::new(-2000.0, 0.0, -9000.0);
    sim.quest_offer = Some(QuestOffer { id: 9, giver });
    sim.quest_template = Some(SimQuest { id: 9, gather_need: 3, gather_at: object, turn_in: giver, ..Default::default() });
    let mut brain = Brain::new(67);
    sim.run(&mut brain, &cfg(), 400.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; actions : {:?}", brain.stats, sim.actions);
    assert_eq!(brain.stats.quest_gathers, 3, "un ramassage par objet");
    assert_eq!(sim.actions.get("quest_gather").copied(), Some(3));
    assert!(brain.status_line().contains("3 ramassage(s), 0 récolte(s), 0 fabrication(s) et 0 achat(s) de quête"));
}

/// Ramassage refusé par le serveur (objet introuvable) : douze essais, puis l'objet est laissé de côté.
#[test]
fn ramassage_sans_effet_laisse_de_cote() {
    let mut sim = monde_aux_quetes();
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    sim.quest_offer = Some(QuestOffer { id: 9, giver });
    sim.quest_template = Some(SimQuest { id: 9, gather_need: 3, gather_at: Pos::new(-2000.0, 0.0, -9000.0), turn_in: giver, ..Default::default() });
    sim.gather_broken = true;
    let mut brain = Brain::new(68);
    sim.run(&mut brain, &cfg(), 300.0, 0.5);
    assert_eq!(sim.actions.get("quest_gather").copied(), Some(12), "{:?}", sim.actions);
    assert!(brain.stats.kills > 0, "il chasse de nouveau");
}

/// Quête dont l'objet se vend en boutique : trois monstres d'abord, puis l'achat chez le marchand (à 6000 unités),
/// enfin la remise ; sans de quoi payer, pas de course pour rien.
#[test]
fn objet_de_quete_achete_chez_le_marchand() {
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    let shop = Pos::new(-2000.0, 0.0, -6000.0);
    let make = || {
        let mut sim = monde_aux_quetes();
        sim.mobs.push(Mob::new(0x5000_0700, Pos::new(-1500.0, 0.0, 1200.0), 3, 40, 2));
        sim.quest_offer = Some(QuestOffer { id: 5, giver });
        sim.quest_template = Some(SimQuest { id: 5, need: 1, mobs: vec![0x5000_0700], area: Pos::new(-1500.0, 0.0, 1200.0), buy_need: 1, buy_at: shop, buy_cost: 300, turn_in: giver, ..Default::default() });
        sim
    };
    let mut sim = make();
    let mut brain = Brain::new(69);
    sim.run(&mut brain, &cfg(), 600.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; actions : {:?}", brain.stats, sim.actions);
    assert_eq!(sim.actions.get("quest_buy").copied(), Some(1));
    assert!(brain.status_line().contains("1 achat(s) de quête"));
    // Pas assez d'argent : ni achat ni remise.
    let mut sim = make();
    sim.me.money = 100;
    let mut brain = Brain::new(70);
    sim.run(&mut brain, &cfg(), 600.0, 0.5);
    assert_eq!(sim.actions.get("quest_buy").copied().unwrap_or(0), 0, "{:?}", sim.actions);
    assert_eq!(sim.quests_done, 0);
}

/// Quête dont l'objet se récolte sur des cadavres : d'abord la compétence et l'outil (à 5000 unités), puis trois
/// récoltes sur les monstres tués, chacune au bout de la barre du client, enfin la remise ; sans de quoi payer la
/// préparation, ni préparation ni récolte.
#[test]
fn objet_de_quete_recolte_sur_les_cadavres() {
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    let area = Pos::new(-1500.0, 0.0, 1200.0);
    let make = || {
        let mut sim = monde_aux_quetes();
        let mobs: Vec<EntityId> = (0..4).map(|i| 0x5000_0800 + i).collect();
        for (i, id) in mobs.iter().enumerate() {
            sim.mobs.push(Mob::new(*id, Pos::new(-1500.0 + 300.0 * i as f32, 0.0, 1200.0), 3, 40, 2));
        }
        // Monstres qui réapparaissent vite : une nouvelle proie est toujours là, la récolte passe avant elle.
        sim.respawn_secs = Some(3.0);
        sim.quest_offer = Some(QuestOffer { id: 6, giver });
        sim.quest_template = Some(SimQuest { id: 6, area, harvest_need: 3, harvest_mobs: mobs, prep_at: Pos::new(-2000.0, 0.0, -5000.0), prep_cost: 400, turn_in: giver, ..Default::default() });
        sim
    };
    let mut sim = make();
    let mut brain = Brain::new(71);
    sim.run(&mut brain, &cfg(), 900.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; actions : {:?}", brain.stats, sim.actions);
    assert_eq!(sim.actions.get("harvest_prep").copied(), Some(1), "{:?}", sim.actions);
    assert_eq!(sim.actions.get("harvest_end").copied(), Some(3), "{:?}", sim.actions);
    assert_eq!(brain.stats.harvests, 3);
    assert!(brain.status_line().contains("3 récolte(s)"));
    // Pas de quoi payer la préparation : ni préparation ni récolte, pas de remise.
    let mut sim = make();
    sim.me.money = 100;
    let mut brain = Brain::new(72);
    sim.run(&mut brain, &cfg(), 600.0, 0.5);
    assert_eq!(sim.actions.get("harvest_prep").copied().unwrap_or(0), 0, "{:?}", sim.actions);
    assert_eq!(sim.actions.get("harvest").copied().unwrap_or(0), 0, "{:?}", sim.actions);
    assert_eq!(sim.quests_done, 0);
}

/// Deux quêtes remplies : la plus proche est rendue d'abord, même si l'autre vient avant dans le journal (son PNJ,
/// loin, peut être injoignable).
#[test]
fn quete_remplie_rendue_au_plus_proche() {
    let mut sim = monde_aux_quetes();
    let far = Pos::new(40_000.0, 0.0, 0.0);
    let near = Pos::new(-1500.0, 0.0, 800.0);
    sim.quests.push(SimQuest { id: 61, turn_in: far, ..Default::default() });
    sim.quests.push(SimQuest { id: 62, turn_in: near, ..Default::default() });
    let mut brain = Brain::new(74);
    sim.run(&mut brain, &cfg(), 40.0, 0.5);
    assert_eq!(sim.quests_done, 1, "{:?}", sim.actions);
    assert!(sim.quests.iter().any(|q| q.id == 61) && !sim.quests.iter().any(|q| q.id == 62));
}

/// Quête dont l'objet se fabrique : un matériau acheté, compétence, recette et outils, deux matériaux récoltés sur
/// les monstres tués, la fabrication, enfin la remise. L'achat du matériau ne retarde pas la préparation (la quête
/// rendue en moins de dix minutes).
#[test]
fn objet_de_quete_fabrique() {
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    let area = Pos::new(-1500.0, 0.0, 1200.0);
    let mut sim = monde_aux_quetes();
    let mobs: Vec<EntityId> = (0..3).map(|i| 0x5000_0900 + i).collect();
    for (i, id) in mobs.iter().enumerate() {
        sim.mobs.push(Mob::new(*id, Pos::new(-1500.0 + 300.0 * i as f32, 0.0, 1200.0), 3, 40, 2));
    }
    sim.respawn_secs = Some(3.0);
    sim.quest_offer = Some(QuestOffer { id: 7, giver });
    sim.quest_template = Some(SimQuest {
        id: 7,
        area,
        harvest_need: 2,
        harvest_mobs: mobs,
        craft_need: 1,
        prep_at: Pos::new(-2000.0, 0.0, -5000.0),
        prep_cost: 900,
        buy_need: 1,
        buy_at: Pos::new(-2500.0, 0.0, -1000.0),
        buy_cost: 60,
        turn_in: giver,
        ..Default::default()
    });
    let mut brain = Brain::new(73);
    sim.run(&mut brain, &cfg(), 500.0, 0.5);
    assert_eq!(sim.quests_done, 1, "quête rendue : {:?} ; actions : {:?}", brain.stats, sim.actions);
    assert_eq!(sim.actions.get("harvest_prep").copied(), Some(1), "{:?}", sim.actions);
    assert_eq!(sim.actions.get("quest_craft").copied(), Some(1), "{:?}", sim.actions);
    assert_eq!(sim.actions.get("quest_buy").copied(), Some(1), "{:?}", sim.actions);
    assert!(brain.status_line().contains("2 récolte(s), 1 fabrication(s)"), "{}", brain.status_line());
}

/// Recette au-dessus de la compétence : le bot s'entraîne (récoltes puis fabrications d'entraînement) bien au-delà des
/// 45 minutes après lesquelles une quête qui n'avance pas est abandonnée ; l'expérience qui monte la garde, puis la
/// vraie fabrication et la remise.
#[test]
fn entrainement_avant_la_recette() {
    let giver = Pos::new(-2000.0, 0.0, 0.0);
    let area = Pos::new(-1500.0, 0.0, 1200.0);
    let mut sim = monde_aux_quetes();
    let mobs: Vec<EntityId> = (0..3).map(|i| 0x5000_0a00 + i).collect();
    for (i, id) in mobs.iter().enumerate() {
        sim.mobs.push(Mob::new(*id, Pos::new(-1500.0 + 300.0 * i as f32, 0.0, 1200.0), 3, 40, 2));
    }
    sim.respawn_secs = Some(3.0);
    sim.me.hp_potions = 200;
    sim.quest_offer = Some(QuestOffer { id: 8, giver });
    sim.quest_template = Some(SimQuest { id: 8, area, harvest_need: 2, harvest_mobs: mobs, craft_need: 1, train_need: 400, prep_at: Pos::new(-2000.0, 0.0, -3000.0), prep_cost: 900, turn_in: giver, ..Default::default() });
    let mut brain = Brain::new(75);
    sim.run(&mut brain, &cfg(), 2900.0, 0.5);
    let q = sim.quests.iter().find(|q| q.id == 8).unwrap_or_else(|| panic!("quête gardée : {:?} ; {:?}", brain.stats, sim.actions));
    assert!(q.trained >= 20 && q.trained < q.train_need, "entraînement en cours : {} fabrication(s)", q.trained);
    assert_eq!(sim.quests_abandoned, 0, "pas abandonnée après 45 min : {:?}", brain.stats);
    let mut left = 40;
    while sim.quests_done == 0 && left > 0 {
        sim.run(&mut brain, &cfg(), 600.0, 0.5);
        left -= 1;
    }
    assert_eq!(sim.quests_done, 1, "rendue après l'entraînement : {:?}", brain.stats);
    assert_eq!(sim.quests_abandoned, 0);
}

/// Un marchand vend une pièce meilleure que celle portée : le bot y va (à 7000 unités), l'achète et la porte, une
/// fois ; trop chère, il n'y va pas.
#[test]
fn achat_d_equipement_chez_le_marchand() {
    let shop = Pos::new(0.0, 0.0, 7000.0);
    let mut sim = monde_aux_quetes();
    sim.gear_shop = Some(GearOffer { at: shop, cost: 400 });
    let mut brain = Brain::new(71);
    sim.run(&mut brain, &cfg(), 300.0, 0.5);
    assert_eq!(sim.gear_bought, 1, "actions : {:?}", sim.actions);
    assert_eq!(sim.actions.get("gear_buy").copied(), Some(1));
    assert!(sim.actions.get("equip").copied().unwrap_or(0) >= 1);
    assert!(brain.status_line().contains("1 pour de l'équipement"), "{}", brain.status_line());
    // Trop cher pour sa bourse : pas de course.
    let mut sim = monde_aux_quetes();
    sim.gear_shop = Some(GearOffer { at: shop, cost: 1_000_000 });
    let mut brain = Brain::new(72);
    sim.run(&mut brain, &cfg(), 300.0, 0.5);
    assert_eq!(sim.actions.get("gear_buy").copied().unwrap_or(0), 0, "{:?}", sim.actions);
    // Achat désactivé : pas de course non plus.
    let mut sim = monde_aux_quetes();
    sim.gear_shop = Some(GearOffer { at: shop, cost: 400 });
    let mut brain = Brain::new(73);
    let c = BotConfig { buy_gear: false, ..cfg() };
    sim.run(&mut brain, &c, 300.0, 0.5);
    assert_eq!(sim.actions.get("gear_buy").copied().unwrap_or(0), 0);
}

/// Groupe de bots : un soigneur soigne son chef dès 80 % de vie (et pas un compagnon ordinaire) et ne frappe pas la cible
/// du chef ; un membre « dégâts » derrière un tank attend que le chef ait engagé sa cible.
#[test]
fn roles_de_groupe_soigneur_et_degats() {
    use archbot::party::Role;
    let master = |hp| PlayerView { id: 42, name: "Chef".into(), pos: Pos::new(200.0, 0.0, 0.0), level: 10, hp, hp_max: 100, attacking: Some(0x5000_0900), ..Default::default() };
    let make = |hp| {
        let mut sim = Sim::new(lanceur());
        sim.skills = soutien();
        sim.master = Some(master(hp));
        sim.mobs.push(Mob::new(0x5000_0900, Pos::new(600.0, 0.0, 0.0), 1, 400, 0));
        sim
    };
    // Soigneur : chef à 70 %, soigné ; la cible du chef n'est pas frappée.
    let mut sim = make(70);
    let mut brain = Brain::new(80);
    brain.hire(42, "Chef", 300.0, (0, 1), sim.now());
    brain.set_party_role(Some(Role::Support), true);
    sim.run(&mut brain, &cfg(), 15.0, 0.5);
    assert!(sim.master_heals >= 1, "chef soigné à 70 % : {:?}", sim.trace);
    assert_eq!(sim.actions.get("attack").copied().unwrap_or(0), 0, "{:?}", sim.actions);
    assert!(brain.status_line().contains("rôle support en groupe"));
    // Compagnon ordinaire : pas de soin à 70 %.
    let mut sim = make(70);
    let mut brain = Brain::new(81);
    brain.hire(42, "Chef", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &cfg(), 15.0, 0.5);
    assert_eq!(sim.master_heals, 0);
    // Dégâts derrière un tank : rien tant que le monstre ne s'en prend pas au chef, puis l'attaque.
    let mut sim = Sim::new(warrior(5, Pos::new(0.0, 0.0, 0.0)));
    sim.master = Some(master(100));
    sim.mobs.push(Mob::new(0x5000_0900, Pos::new(600.0, 0.0, 0.0), 5, 400, 0));
    let mut brain = Brain::new(82);
    brain.hire(42, "Chef", 300.0, (0, 1), sim.now());
    brain.set_party_role(Some(Role::Damage), true);
    sim.run(&mut brain, &cfg(), 10.0, 0.5);
    assert_eq!(sim.actions.get("attack").copied().unwrap_or(0), 0, "attend le tank : {:?}", sim.actions);
    sim.mobs[0].aggro.push(42);
    sim.run(&mut brain, &cfg(), 10.0, 0.5);
    assert!(sim.actions.get("attack").copied().unwrap_or(0) >= 1, "frappe une fois le monstre engagé : {:?}", sim.actions);
    // Hors groupe : le compagnon frappe la cible du chef tout de suite.
    let mut sim = Sim::new(warrior(5, Pos::new(0.0, 0.0, 0.0)));
    sim.master = Some(master(100));
    sim.mobs.push(Mob::new(0x5000_0900, Pos::new(600.0, 0.0, 0.0), 5, 400, 0));
    let mut brain = Brain::new(83);
    brain.hire(42, "Chef", 300.0, (0, 1), sim.now());
    sim.run(&mut brain, &cfg(), 10.0, 0.5);
    assert!(sim.actions.get("attack").copied().unwrap_or(0) >= 1);
}

/// Un bot de niveau 20 pris à partie par une meute mortelle et agressive à 6000 unités à l'est, et deux terrains
/// proposés : celui de la meute (le plus proche) et un terrain paisible à l'ouest.
fn monde_a_la_meute() -> (Sim, Pos, Pos) {
    let (deadly, calm) = (Pos::new(6000.0, 0.0, 0.0), Pos::new(-12_000.0, 0.0, 0.0));
    let mut me = warrior(1, Pos::new(0.0, 0.0, 0.0));
    me.level = 20;
    me.hp = 400;
    me.hp_max = 400;
    let mut sim = Sim::new(me);
    sim.scan_radius = Some(4000.0);
    sim.respawn_secs = Some(10.0);
    for i in 0..6u32 {
        let mut m = Mob::new(0x5000_0300 + i, Pos::new(deadly.x + 150.0 * i as f32, 0.0, 100.0 * (i % 2) as f32), 20, 900, 60);
        m.aggressive = 900.0;
        sim.mobs.push(m);
        sim.mobs.push(Mob::new(0x5000_0400 + i, Pos::new(calm.x - 400.0 * i as f32, 0.0, 300.0 * (i % 2) as f32), 18, 60, 3));
    }
    sim.hunting_grounds = vec![deadly, calm];
    (sim, deadly, calm)
}

/// Prudence : tué par une meute, le bot n'y retourne pas, devient plus prudent et chasse sur l'autre terrain ; sans
/// `ArchBot.LearnFromDeaths`, il y meurt encore et encore.
#[test]
fn mort_retenue_terrain_evite() {
    let (mut sim, deadly, calm) = monde_a_la_meute();
    let cfg = BotConfig { max_pack: 0, ..cfg() };
    let mut brain = Brain::new(31);
    sim.run(&mut brain, &cfg, 900.0, 0.5);
    let (mut old, ..) = monde_a_la_meute();
    let mut naive = Brain::new(31);
    old.run(&mut naive, &BotConfig { learn_from_deaths: false, ..cfg.clone() }, 900.0, 0.5);
    assert!((1..=2).contains(&brain.stats.deaths), "{:?}", brain.stats);
    assert!(naive.stats.deaths >= brain.stats.deaths * 3, "sans mémoire : {:?}", naive.stats);
    assert!(brain.camp().is_some_and(|c| c.dist2d(calm) <= 5000.0 && c.dist2d(deadly) > 5000.0), "chasse ailleurs : {:?}", brain.camp());
    assert!(brain.stats.kills > naive.stats.kills, "{:?} / {:?}", brain.stats, naive.stats);
}

/// Meute : le nombre de monstres à affronter à la fois (`ArchBot.MaxPack`) l'écarte avant même la première mort.
#[test]
fn meute_trop_nombreuse_laissee() {
    let (mut sim, deadly, _) = monde_a_la_meute();
    let mut brain = Brain::new(32);
    sim.run(&mut brain, &BotConfig { max_pack: 3, ..cfg() }, 600.0, 0.5);
    assert!(sim.mobs.iter().filter(|m| m.pos.dist2d(deadly) < 3000.0).all(|m| m.hp == m.hp_max || !m.aggro.is_empty()), "la meute n'est pas attaquée");
    assert!(brain.stats.kills >= 5, "{:?}", brain.stats);
}

/// Fuites répétées : un terrain trop dur, dont le bot s'échappe à chaque fois, est quitté pour un autre ; sans
/// `ArchBot.LearnFromDeaths`, il y retourne sans cesse.
#[test]
fn fuites_repetees_terrain_quitte() {
    let (hard, calm) = (Pos::new(1500.0, 0.0, 0.0), Pos::new(-40_000.0, 0.0, 0.0));
    let play = |learn: bool| {
        let mut me = warrior(20, Pos::new(0.0, 0.0, 0.0));
        me.home = Pos::new(-6000.0, 0.0, 0.0);
        me.level = 20;
        let mut sim = Sim::new(me);
        sim.scan_radius = Some(4000.0);
        sim.respawn_secs = Some(60.0);
        // Deux monstres trop durs, et un faible à côté : une victoire de temps en temps, qui le retenait sur place.
        for i in 0..2u32 {
            sim.mobs.push(Mob::new(0x5000_0300 + i, Pos::new(hard.x + 300.0 * i as f32, 0.0, 0.0), 20, 6000, 12));
        }
        sim.mobs.push(Mob::new(0x5000_0350, Pos::new(-1500.0, 0.0, 0.0), 18, 60, 3));
        for i in 0..6u32 {
            sim.mobs.push(Mob::new(0x5000_0400 + i, Pos::new(calm.x - 400.0 * i as f32, 0.0, 0.0), 18, 60, 3));
        }
        sim.hunting_grounds = vec![calm];
        let mut brain = Brain::new(51);
        sim.run(&mut brain, &BotConfig { learn_from_deaths: learn, ..cfg() }, 1800.0, 0.5);
        brain
    };
    let (brain, naive) = (play(true), play(false));
    assert!(brain.stats.grounds_left >= 1 && brain.stats.deaths == 0, "{:?}", brain.stats);
    assert!(brain.camp().is_some_and(|c| c.dist2d(calm) <= 5000.0), "{:?}", brain.camp());
    assert!(naive.camp().is_some_and(|c| c.dist2d(calm) > 30_000.0), "sans la leçon, il reste : {:?}", naive.camp());
    assert!(brain.stats.kills > 5 * naive.stats.kills.max(1), "{} contre {}", brain.stats.kills, naive.stats.kills);
}

/// Terrains vides : deux terrains proches où rien n'apparaît, un bon plus loin. Le bot écarte les vides au lieu d'aller de
/// l'un à l'autre, et chasse sur le troisième.
#[test]
fn terrains_vides_ecartes() {
    let (a, b, good) = (Pos::new(8000.0, 0.0, 0.0), Pos::new(17_000.0, 0.0, 0.0), Pos::new(40_000.0, 0.0, 0.0));
    let mut me = warrior(5, Pos::new(0.0, 0.0, 0.0));
    me.level = 5;
    let mut sim = Sim::new(me);
    sim.scan_radius = Some(4000.0);
    sim.respawn_secs = Some(10.0);
    for i in 0..6u32 {
        sim.mobs.push(Mob::new(0x5000_0400 + i, Pos::new(good.x + 400.0 * i as f32, 0.0, 0.0), 4, 60, 3));
    }
    sim.hunting_grounds = vec![a, b, good];
    let mut brain = Brain::new(61);
    sim.run(&mut brain, &cfg(), 1200.0, 0.5);
    assert!(brain.stats.kills >= 5, "{:?}", brain.stats);
    assert_eq!(brain.stats.empty_grounds, 2, "{:?}", brain.stats);
    assert!(brain.camp().is_some_and(|c| c.dist2d(good) <= 5000.0), "{:?}", brain.camp());
}
