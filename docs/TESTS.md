# Tests — procédure et résultats (état au 9 novembre 2026, ArchCore `6b1bf96`)

Trois familles, à ne pas confondre : **tests unitaires du moteur** (monde simulé, sans serveur), **tests
d'intégration serveur** (vrai ArchCore, vraies bases, client simulé à travers le vrai protocole), **tests en
jeu** (client ArchLord réel). Un test compilé n'est pas un test réussi ; un test unitaire ne prouve rien sur le
serveur ; un test serveur ne prouve rien sur le rendu dans le client.

## 1. Tests unitaires du moteur (`cargo test` dans ArchBot)

126 tests : 75 unitaires (géométrie, configuration et validation, états, A* et contournement, traversée des
cellules, navigation et blocage, ciblage, survie, classes, formation, commandes, population, métriques,
cerveau : riposte → butin → exploration, mort et résurrection, fuite et repos, compagnon, classe à distance,
cible inaccessible, exploration qui s'éloigne puis campe, progression d'expérience en 64 bits, choix des bots à faire sortir quand la population visée baisse, bot déplacé loin de son point d'ancrage, soin du plus blessé, soin de groupe dans la zone, renforcements entretenus, purge d'un allié, part de bourse par emplacement, mesure du processus) et 51 scénarios dans un monde simulé
(`tests/scenarios.rs`) :

| Test de la mission | Scénario | Résultat |
|---|---|---|
| 2 — Déplacement | `deplacement_atteint_la_destination`, `deplacement_contourne_les_obstacles` (enceinte avec une porte, aucune case bloquée traversée) | PASS |
| 3 — Combat | `combat_detecte_attaque_tue_et_ramasse`, `riposte_a_une_attaque` | PASS |
| 4 — Autonomie | `autonomie_sur_la_duree` (900 s simulées, monstres qui réapparaissent, aucun état tenu anormalement ; 2,5 milliards d'expérience par victoire : gains comptés au-delà de 2³², montées de niveau) | PASS |
| 5 — Compagnon | `compagnon_suit_et_repond_aux_commandes` (suivi, stay, come, défense du maître) | PASS |
| mort / fuite / potions | `mort_resurrection_et_reprise`, `fuite_devant_le_surnombre`, `potions_en_combat` | PASS |
| Terrains de chasse | `voyage_vers_un_terrain_de_son_niveau` (bot de niveau 20, village de monstres de niveau 3 : un départ, arrivée à 24 000 unités, 6 victoires sur place, aucun mur traversé), `terrain_inaccessible_abandonne` (terrain enclos : abandonné après trois étapes manquées, bot hors de l'enceinte), `terrains_de_chasse_desactives` | PASS |
| Portails | `portail_vers_un_terrain_lointain` (aucun terrain à pied : marche au portail, trajet payé, arrivée à 80 000 unités, terrain rejoint et chasse), `portail_seulement_quand_il_le_faut` (terrain à pied bien plus proche préféré ; pas de quoi payer ; option désactivée), `portail_refuse_terrain_ecarte` (trajet refusé : un seul essai en 400 s), `portails_enchaines` (deux trajets à la suite, 250 pièces payées, terrain rejoint et chasse ; 300 pièces ne suffisent pas avec la marge de 30 %) | PASS |
| Soutien | `compagnon_soigne_et_renforce_son_maitre` (maître à 30 % de PV à 2000 unités : rejoint, soigné, renforcé sans relance tant que l'effet dure, renforcement propre entretenu, aucune incantation interrompue), `renforcement_relance_a_expiration` (effet de 20 s relancé à chaque fin pendant l'exploration ; rien avec `Buffs = 0`), `soutien_des_allies_desactive` | PASS |
| Réparation | `reparation_puis_retour_a_la_chasse` (équipement usé en chassant : course chez le réparateur, réparation payée, retour sur son terrain et chasse reprise, pas de course chez le marchand), `reparation_pas_de_course_inutile` (équipement encore bon, pas de quoi payer, sac plein, option désactivée) | PASS |
| Munitions | `archer_rachete_ses_fleches_et_reprend_la_chasse` (archer sans flèche : aucune proie engagée, course chez le marchand, 1000 flèches payées, chasse reprise), `archer_sans_fleche_attaque_fuit` (attaqué sans flèche : fuite vers le marchand, puis achat), `munitions_pas_de_course_inutile` (carquois garni, marchand sans flèches, pas de quoi payer, `AmmoStock = 0`, guerrier) | PASS |
| Entraînement | `entrainement_avant_la_recette` (recette au-dessus de la compétence : 400 fabrications d'entraînement prévues, la quête gardée au-delà de 45 minutes tant que l'expérience monte, puis fabriquée et rendue ; échoue sans `QuestView::progress`) | PASS |
| Parchemins | `parchemin_aller_retour_pour_une_course_lointaine` (marchand à 40 000 unités près du village : aller-retour lu, achat, retour au terrain par l'aller-retour, chasse reprise ; avec des retours au village seuls, un lu à l'aller ; `TravelScrolls` à 0, aucun) | PASS |
| Marchands | `marchand_rachete_les_potions_et_retourne_chasser` (chasse, potions presque épuisées : course à 12 000 unités, potions rachetées, retour sur son terrain et chasse reprise), `marchand_sac_plein_vendu`, `marchand_pas_de_course_inutile` (pas d'argent pour cinq potions, ou option désactivée) | PASS |
| 7 — Charge (moteur seul) | `cout_de_cent_cerveaux` : 100 cerveaux × 1000 tours, **1,06 µs par pensée** (débogage, monde simulé compris) | PASS |

## 2. Tests d'intégration serveur (`archcore sim bots`, vrai protocole)

Serveur ArchCore (branche `archbot`, release) sur les bases `archcore_test_*` complètes (12 802 points
d'apparition), `ARCHCORE_CONF_DIR=config_test`, compte MJ `gmtest`. Commande :
`archcore sim bots gmtest gmtest GmTest 3`. **Résultat : 16 PASS, 0 FAIL, 0 BLOCKED, 0 NOT RUN** (18 points
depuis le pont Claude : un message libre et deux messages enchaînés, chacun suivi d'une réponse).

| Test de la mission | Vérification | Résultat |
|---|---|---|
| 1 — Création | `/bot spawn 3` : 3 personnages créés (compte, modèle, niveau, équipement de départ), chargés, entrés | PASS |
| 1 — Visibilité | AGPMCHARACTER op 0 des bots reçus par le client simulé (Braekrian, Baved, Caod) | PASS |
| 2 — Déplacement | 0x40 d'un bot avec destination reçu par le client | PASS |
| 5 — Compagnon | `/bot hire`, invitation de groupe du bot, groupe formé, suivi à 300 unités du MJ, `stay`, `status`, `come` | PASS |
| 3 — Combat | le compagnon frappe la cible du MJ (Green Worm, résultat 5) ; en attitude offensive il engage de lui-même | PASS |
| 6 — Persistance | 9 personnages de bots repris au redémarrage (« 9 personnage(s) de bot en base », réentrée avec niveau, position, objets) | PASS (observé au journal) |
| métriques, départ | `/bot stats`, `/bot dismiss`, `/bot despawn <nom>`, retrait de la vue (op 2/3) | PASS |

Observé dans le journal du serveur pendant ces sessions : monstres tués par les bots autonomes (Dark Spider,
Giant Bat, Green Worm), montées de niveau (1 → 3, 3 → 4), 58 ramassages (or, potions, objets), potions bues,
compétences apprises (Invincible State…), aucun avertissement ni erreur du module ; tours d'IA de 0,1 ms
(dernier) à 14 ms (maximum, au démarrage) pour 5 à 9 bots.

## 3. Test de charge (Test 7) — **PASS** (mesure réelle, serveur de test)

Commande : `archcore sim bots gmtest gmtest GmTest load 1,10,25,50,100` ; serveur release, bases
`archcore_test_*`, `archbot.conf` : `MaxBots = 150`, `SpawnIntervalMs = 500`, `BotsPerTick = 50`,
`AIUpdateIntervalMs = 500`, `FarTickDivisor = 1` (tous les bots pensent, aucun vrai joueur n'étant requis),
`Debug = 1`. À chaque palier : population fixée, attente des entrées, métriques remises à zéro, 60 s de jeu,
relevé `/bot stats`. CPU et mémoire du processus `archcore.exe` relevés toutes les 10 s par `Get-Process`
(machine : Windows 11, 16 processeurs logiques ; le serveur partage la machine avec MariaDB).

| Bots | Tours d'IA en 60 s | Durée d'un tour : moyenne / EMA / maximum | Pensées | Monstres tués | CPU du processus (% des 16 cœurs) | Mémoire (Mo) |
|---|---|---|---|---|---|---|
| 1 | 118 | 0,27 / 0,19 / 3,25 ms | 118 | 0 | 0,03–0,08 | 184,5 |
| 10 | 118 | 2,56 / 2,42 / 15,2 ms | 1180 | 13 | 0,02–0,09 | 184,6 |
| 25 | 117 | 6,98 / 5,17 / **331 ms** | 2925 | 26 | 0,04–0,14 | 184,6 |
| 50 | 118 | 7,36 / 8,70 / 22,3 ms | 5900 | 54 | 0,08–0,16 | 184,6–184,9 |
| 100 | 117 | 9,56 / 14,1 / 22,8 ms | 5850 | 84 | 0,08–0,24 | 185,2 |

Lecture :

- Un tour d'IA dure **moins de 10 ms en moyenne avec 100 bots** (verrou du monde tenu d'autant, toutes les
  500 ms) ; avec `BotsPerTick = 50`, chaque bot pense une fois par seconde à 100 bots (5850 pensées par
  minute), toutes les 500 ms en dessous de 50.
- Le maximum de 331 ms au palier 25 coïncide avec la seule « requête lente » du journal (`UPDATE
  character_items`, 308 ms) : une attente de MariaDB sous le verrou du monde, propre au modèle d'ArchCore
  (les écritures ont lieu sous le verrou), pas un calcul de l'IA. Les autres maxima restent sous 23 ms.
- CPU : le processus entier (serveur monde, 100 bots qui combattent, écritures SQL) reste sous 0,25 % de
  la machine, soit environ 3 à 4 % d'un cœur. Mémoire : +0,7 Mo pour 100 bots (184,5 → 185,2 Mo).
- Aucune erreur du module, aucun bot bloqué dans un état invalide (états observés au palier 100 : 16 idle,
  50 exploring, 24 combat, 1 fleeing, 2 recovering, 7 looting), 227 ramassages et 84 monstres tués en une
  minute. Aucune mort de bot pendant la mesure (niveaux 1 à 5 face à des monstres de niveau proche).

Seconde mesure, 17 décembre 2026 (ArchCore `aa56905`, mêmes réglages, `MaxBots = 250`, paliers 25, 50, 100 et 200), avant
et après l'étalement des ventes :

| Bots | Tour d'IA avant : moyenne / maximum | Tour d'IA après : moyenne / maximum | Monstres tués après |
|---|---|---|---|
| 25 | 18,8 / 478 ms | 10,0 / 35 ms | 63 |
| 50 | 15,2 / 43 ms | 23,3 / 69 ms | 116 |
| 100 | 21,7 / 195 ms | 31,7 / 73 ms | 175 |
| 200 | 26,5 / 92 ms | 31,3 / 83 ms | 251 |

Le tour le plus long baisse ; la moyenne, non : le travail est réparti, pas supprimé, et dépend surtout de ce que font les
bots pendant la minute (13 passages chez le marchand au palier 50). À 200 bots, l'IA tient le verrou du monde 6 % du temps
et chaque bot pense toutes les deux secondes (`BotsPerTick = 50`). Les étapes les plus longues sont des écritures en base
(quête rendue 58 ms, marchand 31 ms) et la recherche d'un long trajet (48 ms). Les bots de l'essai débutent : leurs sacs
sont presque vides. Avec 20 bots avancés pendant 30 min, le tour le plus long passe de 1290 à 214 ms, dont 183 ms
pour le recensement du premier tour. 0 erreur.

Ce qui n'est **pas** mesuré : l'effet de vrais clients connectés en nombre (le trafic sortant vers les
clients qui voient les bots), un serveur plus modeste qu'un poste de bureau, des bots de haut niveau avec de
nombreuses compétences, plus de 200 bots.

## 3 bis. Essai sur serveur réel du 9 novembre 2026 (ArchCore `6b1bf96`) — **PASS**

ArchCore `6b1bf96` (quêtes, titres, maîtrises et courbe d'expérience de Webzen en 64 bits, Gacha) patché sur
une copie de travail, compilé en release dans son propre `CARGO_TARGET_DIR`. Serveur de test 11102 / 11108,
bases `archcore_test_*` (3 235 quêtes, 780 objets du monde à quêtes, 2 768 titres, 287 maîtrises, `level_exp`
1-121 : 6 298 132 446 points pour passer le niveau 120), sauvegardées avant l'essai
(`Sauvegardes-bases/2026-11-09-avant-archbot`). `archbot.conf` : `InitialPopulation = 12`, `MaxBots = 30`,
`Debug = 1`, le reste par défaut (niveaux 1-10, `FarTickDivisor = 4`). 100 personnages de bots déjà en base
(essais du 2 novembre) : repris, aucun créé. Durée : **17 min** de serveur (10:59 → 11:17), 12 à 20 bots
autonomes et 1 compagnon. CPU et mémoire du processus relevés toutes les 10 s (`Get-Process`, 101 relevés).

| Étape | Commande | Résultat |
|---|---|---|
| Bout en bout | `archcore sim bots gmtest gmtest GmTest 3` | **16 PASS**, 0 FAIL (création, visibilité, déplacement, compagnon, ordres, combat, métriques, départ) |
| Compagnon, 12 min | `archcore sim bots gmtest gmtest GmTest companion test test Testeur 12` | **8 PASS**, 0 FAIL — voir ci-dessous |
| Charge | `archcore sim bots gmtest gmtest GmTest load 5,10,20` | 13, 13 puis 20 bots : tours de 3,6 / 4,5 / 4,3 ms en moyenne (max 17,8 ms), 0 erreur |

Compagnon : `Testeur` (compte `test`, sans droits MJ, mis au niveau 15 le temps de l'essai puis remis au
niveau 1) est posé par le MJ au point de chasse des Vers verts ; `/bot hire` sans nom engage Huzym, le bot
libre le plus proche, qui l'invite ; groupe formé ; Huzym rejoint son maître depuis le village. 6 min en
attitude défensive (le joueur attaque un monstre toutes les 15 s), 6 min en attitude offensive (le joueur se
promène sur un cercle de 1 500 unités) : **52 déplacements, 238 coups sur 6 cibles, 29 victoires, 73
ramassages, 2 niveaux, 0 mort**, écart maximal de 2 179 unités entre sa destination et le maître (pendant les
marches de celui-ci). Puis `/exp 5000000000 "Huzym"` : il passe au niveau 80 et son statut annonce
« 79 niveau(x) et 5000000363 point(s) d'expérience gagnés » — l'expérience en 64 bits est lue et comptée de
bout en bout. `/bot dismiss`, puis niveau rétabli (à celui de l'embauche, 1 : le scénario relit désormais le niveau atteint avant le don).

Sur l'ensemble de l'essai (journal du serveur) : **360 monstres tués par les bots** (Green Worm 216, Yellow
Worm 121, Deer, Dark Spider, Young Barrick, Giant Bat, Rock Spider), 1 104 ramassages, 16 montées de niveau en chasse (niveaux 1 à 5) plus celle du don d'expérience,
8 changements d'équipement, 7 compétences apprises, potions bues, fuites et repos ; **2 morts de bots, suivies
chacune d'une résurrection au point de la région 8 à 11 s plus tard** et d'une reprise de la chasse. Tours
d'IA : 2,6 ms en moyenne à 13 bots, 44,5 ms au plus (une fois). CPU du processus entier : **0,08 % de la
machine en moyenne, 0,20 % au plus** (16 cœurs : 1,3 à 3 % d'un cœur), mémoire stable à 205 Mo. **Aucune
erreur ni aucun avertissement du module**, aucune requête lente ; les seuls avertissements du serveur sont
les reconnexions du compte MJ entre deux scénarios et une connexion de simulateur fermée par le client.
Quêtes, titres et Gacha : rien de déclenché par les bots, rien de cassé (les bots n'en prennent ni n'en
utilisent ; les compteurs de titre d'ArchCore avancent seuls sans objectif accepté).

Ce que cet essai ne prouvait pas, repris dans la seconde passe ci-dessous : l'arrêt propre (serveur arrêté par
`taskkill /F`) et la baisse de population (le palier « 5 » gardait 13 bots). Reste non prouvé : un bot de haut
niveau en chasse réelle (seul le don d'expérience atteint le niveau 80) ; aucun vrai client.

### Seconde passe du 9 novembre 2026 (11:26 → 11:37, puis vérification)

Même serveur de test, exe recompilé avec la sortie des bots en trop. Le serveur est lancé dans sa propre console
(`Start-Process`, sortie redirigée) pour pouvoir recevoir un vrai Ctrl+C.

| Point | Résultat |
|---|---|
| `sim bots … load 5,10,20` | **5, 10 puis 20 bots** : à `/bot population 5`, 7 des 12 bots se déconnectent (« 7 bot(s) en trop se déconnectent (au calme d'abord) ») en moins de 10 s ; puis 10, puis 20 par la réserve. Tours de 4,2 / 4,0 / 4,9 ms en moyenne, 0 erreur. Les bots sortis gardent niveau et expérience (Zeidrirn niveau 5, 352 points ; `sessions` + 1, `last_seen` à l'heure de sortie) et reviennent tels quels aux paliers suivants. |
| `sim bots … companion test test Testeur 6` (corrigé) | **8 PASS**, 0 FAIL. Cydeigia (niveau 6) : 40 déplacements, 50 coups sur 7 cibles, 60 victoires, 107 ramassages, 0 mort ; 5 000 000 000 points comptés ; niveau relu avant le don (6) et rétabli à 6 ; Testeur remis au niveau 1. |
| Arrêt propre (Ctrl+C) | `tokio::signal::ctrl_c` reçu (« arrêt… ») ; `archbot::shutdown` fait sortir les **20 bots** (« 20 bot(s) sorti(s) du monde ») par `remove_player` dans la même seconde, avant la fermeture des bases ; processus terminé en moins d'une seconde. **20 / 20 positions en base identiques** à celles du journal de sortie, `last_seen` mis à jour. Aucune erreur ; les deux seuls avertissements du journal sont une reconnexion du compte MJ et une connexion de simulateur fermée par le client. |

Défaut trouvé pendant cette passe et corrigé : des bots relançaient sans fin des compétences qui exigent une arme
qu'ils ne tiennent pas (Dual Shot, Dual Slash, Flame Core) : **2 840 refus** du serveur en 11 min à 20 bots
(1 834 actions `cast`, tours de 11 ms en moyenne). La perception écarte désormais ces compétences (contrôle
`requirement::met` d'ArchCore) : **0 refus en 14 min sur deux passes (20 à 24 bots), 107 actions cast au lieu de 1 834 sur une durée comparable**.

Second défaut trouvé et corrigé : un bot déplacé loin de son point d'ancrage (amené par `/move` devant le MJ
depuis un autre village, à un million d'unités) restait inactif, ses buts d'exploration n'ayant pas de chemin
(Brunyrn : immobile sur plusieurs sessions). `sim bots … 3` à 20 bots donnait alors **13 PASS, 3 FAIL**
(aucun déplacement des bots amenés ; le compagnon ne frappait pas la cible du MJ, déjà prise par des bots
laissés au point de chasse par les essais précédents). Le moteur recentre désormais l'exploration là où est le
bot au-delà de 36 000 unités (2 × 6 × `ExploreRadius`). Après correction, même serveur, 20 à 24 bots :
**16 PASS, 0 FAIL** (Brunyrn se déplace), puis arrêt par Ctrl+C : 20 bots sortis, **20 / 20 positions
identiques** en base. Avertissements des deux dernières passes : deux requêtes lentes de MariaDB (243 et
346 ms, `character_items`), une reconnexion du compte MJ, deux connexions de simulateur fermées ; aucun du module.

Arrêt d'ArchCore : Ctrl+C, la fermeture de la console et la fin d'un compte à rebours (`server shutdown`,
`/announce_restart` avec `World.ExitOnRestart = 1`) mènent au même arrêt propre (`server::run` : `archbot::shutdown`,
`world::shutdown::run`, fermeture des bases). Vérifié le 14 décembre 2026 : 20 bots en jeu, `archcore sim shutdown`
(redémarrage dans 2 s) → « 20 bot(s) sorti(s) du monde » une seconde avant la sortie des 2 joueurs, « arrêt
terminé », 0 erreur. Ancienne note, avant qu'ArchCore fasse aboutir le compte à rebours à ce chemin : le seul arrêt
propre était Ctrl+C. Sous Windows sans console, il faut l'envoyer par
`AttachConsole` + `GenerateConsoleCtrlEvent` (script utilisé : un PowerShell qui s'attache à la console du
serveur). `server shutdown` / `/announce_restart` avec `World.ExitOnRestart = 1` finissent par
`std::process::exit(0)` sans passer par cette séquence : les bots ne sont pas sortis proprement et les bases ne
sont pas fermées. Il faudrait qu'ArchCore fasse aboutir le compte à rebours au même chemin que Ctrl+C (par
exemple un `tokio::sync::Notify` attendu avec `ctrl_c()` dans `server::run`).

## 4. Tests en jeu (client ArchLord réel) — **NOT RUN**

Rien n'a été vérifié avec le vrai client : la visibilité des bots, leurs déplacements et leurs coups ont été
vérifiés sur ce que le serveur envoie à un client simulé, qui lit les mêmes paquets que le client.

## 5. Tests d'ArchCore

Le 11 décembre 2026, ArchCore `aa56905` patché : 421 tests du serveur (dont 3 de l'adaptateur : expérience en 64 bits,
terrains de chasse par niveau, renforcement réel ou sort vide) et les 62 d'ArchBot passent ; `archcore sim bots gmtest gmtest GmTest 3` sur le serveur de test (bases `archcore_test_*`, population
initiale 0) : **16 PASS, 0 FAIL** ; `sim lang` et `sim quest` OK avec le même exécutable, journal du serveur sans erreur. Terrains de chasse : 14 524 terrains tirés des points d'apparition ; avec 10 bots
autonomes pendant 5 min, quatre départs (niveaux 2 à 4, 12 000 à 15 000 unités, l'un vers les Vers verts au nord
d'Anchorville), trois bots relevés en base à moins de 1500 unités de leur terrain, le quatrième en route ; 0 erreur. Marchands :
29 marchands de potions recensés ; avec 10 bots (`PotionStock = 100`, 20 000 pièces chacun) pendant 6 min, 7
passages chez 3 marchands (Darryl, Giridium, Zion), de 4 à 117 objets vendus, 68 à 100 potions de vie achetées
(et 33 à 46 de mana pour les lanceurs de sorts) par les paquets du client, puis départs vers les terrains de chasse ;
0 erreur ; `sim bots` 16 PASS sur 16. Soutien (`ARCHCORE_TRACE=1`, 10 bots, 4 min) : Speed Attack (+18 % de vitesse
d'attaque, 264 s) lancé une fois par les deux bots qui l'avaient appris, pas relancé tant qu'il dure ; un premier essai
avait montré Invincible State (sort de 20 s sans effet, appris par tous) relancé toutes les 20 s : ces sorts vides sont
depuis écartés. Aucun bot groupé : le soin d'un allié n'a pas été vu en réel. 0 erreur ; `sim bots` 16 PASS sur 16. Réparation :
28 réparateurs recensés ; équipement porté des bots mis à 5 points de durabilité en base, 10 bots : 8 passages chez
4 réparateurs (Halo, Brin Ironsmasher, Pirerlier, Fosteros), 1 à 7 objets réparés par passage (46 à 1 179 pièces),
tout porté de nouveau à pleine durabilité (relevé en base), aucun refus ; 0 erreur ; `sim bots` 16 PASS sur 16.
Portails : 298 trajets utilisables recensés ; 20 bots (`MaxTravelUnits = 15000`) pendant 7 min : 9 départs par un
portail sur 11 (niveaux 4 à 7), 9 trajets payés (100 pièces) d'Anchorville vers Scout's Rest et de Norine vers Old
Tent Village (noms coréens des points dans le journal), arrivées à moins de 1500 unités du terrain visé, aucun refus ;
relevé ensuite : 7 à 12 victoires par bot sur place, une mort à l'arrivée ; 0 erreur ; `sim bots` 16 PASS sur 16.
Munitions (`ARCHCORE_TRACE=1`, 20 bots, 5 min) : 29 marchands de potions dont 24 vendent des munitions ; les trois
archers créés sans flèches les rachètent (1000 flèches chacun, chez Zion et Darryl ; Thaepeim, à Scout's Rest, va
jusqu'à Darryl à 63 000 unités), aucune attaque arrêtée faute de flèche, puis 9 et 12 victoires pour deux d'entre
eux ; le troisième reprend un portail vers son terrain et tire de nouveau. Flèches à 0 pièce (prix 0,1 arrondi par
l'import d'ArchCore). 0 erreur ; `sim bots` 16 PASS sur 16.
Quêtes (`ARCHCORE_TRACE=1`, 20 bots de niveau 2 à 7, 15 min) : 380 PNJ de quête et 1 137 quêtes de chasse à la portée
des bots recensés ; 21 quêtes prises chez 4 PNJ (Rembrandt, Terran, Bosren, Morien : The Human Village, Hunting Green
Mold, Worry of Bosren, Bat's Ring), 11 rendues contre leur récompense (dont deux Bat's Ring, où l'objet laissé par les
monstres est réuni), aucune prise ni remise refusée, aucun abandon ; 0 erreur ; `sim bots` 16 PASS sur 16.
Quêtes de messager (20 bots, dont cinq passés au niveau 15 en base, 12 min) : 1 882 quêtes de chasse ou de messager
recensées ; 49 quêtes prises, 38 rendues, aucun refus, aucun abandon ; les bots de niveau 15 suivent la suite
d'Anchorville (Dispatching Delegates, The Human Village, The Lost Anchor, Retrieve the Anchor), des messages portés à
un autre PNJ (Deliver the Magical Medicine, Fortune Teller of Norine avec la carte remise au départ) ; 0 erreur ;
`sim bots` 16 PASS sur 16. Un premier essai avait montré des bots revenus prendre une quête déjà en cours (offre de
l'hôte pas encore refaite) : corrigé.
Ramassage (`ARCHCORE_TRACE=1`, 20 bots dont cinq de niveau 15, 15 min) : 2 462 quêtes à la portée des bots et 609
objets du monde où ramasser recensés ; 58 quêtes prises, 46 rendues, 4 ramassages sur l'objet du monde de Materials
for Fortune Telling (prise chez Tinklen, ramassage, remise à Tinklen), aucun ramassage ni quête refusés ; 0 erreur ;
`sim bots` 16 PASS sur 16.
Achats de quête (`ARCHCORE_TRACE=1`, 20 bots dont cinq de niveau 15, 15 min) : 2 633 quêtes à la portée des bots, 72
objets de quête en boutique ; 66 quêtes prises, 46 rendues, 3 achats pour une quête (Short Sword chez Mecante pour
Short Sword's Time, deux fois ; 2 Small Life Potion chez Giridium pour Ingredients for the dish), chaque quête rendue
ensuite ; 0 erreur. Le même essai a montré un archer qui changeait d'arme toutes les 30 s (arc et arbalète du même
niveau, chacun laissant l'autre main vide) : corrigé, puis 7 min de plus sans aucun changement d'arme en boucle, 3
achats de quête, 0 erreur.
Équipement (`ARCHCORE_TRACE=1`, 20 bots dont cinq de niveau 15 avec 20 000 pièces, 9 min) : 74 marchands
d'équipement recensés ; 9 passages, 15 pièces achetées (Scimitar et Swordman Gauntlets chez Shorty, Bone Staff et High
Wizard Wristband chez Paula, Long Bow chez Shakil…), chacune portée dans la seconde ; aucun changement de pièce en
boucle ; 62 quêtes prises au passage ; 0 erreur ; `sim bots` 16 PASS sur 16.
Groupes de bots (`ARCHCORE_TRACE=1`, 20 bots, `BotPartyMinutes = 8`, deux fois 10 min) : 6 groupes formés en une
minute et demie (Ozir mène Peban et Cadamern, Braethrur mène Thaepeim…), chaque invitation acceptée par ArchCore ;
les membres suivent leur chef et frappent sa cible (Braethrur 35 attaques et Thaepeim 32, Zeidrirn 18 et Cydeigia
12) ; groupes dissous à l'heure, un membre parti avant ; 0 erreur. Le premier essai montrait la population monter à
31 bots, les membres ne comptant plus comme autonomes : corrigé, la population reste à 20.

Rôles en combat (`ARCHCORE_TRACE=1`, 20 bots, `BotPartyMinutes = 8`, 9 puis 10 min) : 7 groupes, dont 5 menés par un
tank (« Zeidrirn (niveau 7, tank) mène Cydeigia (dégâts) ») ; derrière un tank, 42 des 45 attaques des membres
« dégâts » visent une cible que le chef frappe déjà (les 3 autres : ripostes) ; 0 erreur ; `sim bots` 16 PASS sur 16.
Krishaegu (DragonScion, niveau 2) n'a pas combattu : son village de départ n'a ni terrain de chasse ni portail.

Quêtes des objets du monde (20 bots, 10 min, puis un essai dirigé) : 380 PNJ et 51 objets du monde donneurs, 2 657
quêtes à la portée des bots ; ces quêtes demandant le niveau 28 au moins, aucune n'est prise par les bots de test.
Cybrudrun passée orque de niveau 52 près d'Ivory Grave, « Strange Signs » en cours : la rend à l'objet 152502319,
y prend « Crisis of Ivory Grave Village » puis part chasser le Suddener ; 0 erreur ; `sim bots` 16 PASS sur 16.

Récolte sur les cadavres (20 bots, 15 min, puis un essai dirigé) : 2 998 quêtes à la portée des bots ; les premières
quêtes de récolte demandant le niveau 7 à 9, aucune n'est prise par les bots de test (niveaux 2 à 7). Ozir, Huzym et
Kretyth passés humains de niveau 8 : « Test of Suspicion » prise chez Rembrandt, Collection Skill apprise chez Kauman
(300 or), Gathering Knife acheté (200), puis 6 récoltes et 1 échec sur les cerfs, la quête rendue par Huzym et Ozir ;
0 erreur. Le premier essai a montré que le bot engageait un nouveau monstre avant de récolter : la récolte passe
désormais avant (le scénario du simulateur ne reproduit pas ce cas).

Équipement selon les caractéristiques (20 bots, 10 min ; Ozir, Huzym, Kretyth, Peban et Zeidrirn au niveau 15 avec
20 000 pièces) : 42 changements d'équipement (« Huzym s'équipe (partie 10, niveau d'objet 14, valeur +11.4) »), 2 au
plus sur une même partie d'un même bot, jamais de retour à la pièce ôtée ; 17 pièces d'équipement achetées chez les marchands
d'armes (Hammer Staff et Bone Staff chez Paula, Light Crossbow chez Shakil et White, Mace chez Shorty…) ; 182
victoires, 0 erreur. `sim bots` 16/16 ensuite.

Portails enchaînés (298 trajets, 944 enchaînements recensés) : 20 bots pendant 10 min, 5 départs par un seul portail
(Anchorville → Scout's Rest, Norine → Old Tent Village), 0 erreur. Essai dirigé : Ozir (niveau 8) et Huzym
(niveau 6), 20 000 pièces, placés à l'Autel du sang, sans terrain à pied : chacun part « par 3 portails » (Autel du
sang → Derivel → Laplesia → Old Tent Village, 1700 + 3400 + 2900 pièces taxe comprise), enchaîne les trois trajets en
quatre secondes et chasse à l'arrivée (Red Eyeball, Deer, Green Mold) ; 545 victoires en tout, 0 erreur. `sim bots`
16/16 ensuite.

Courses des compagnons (15 décembre 2026) : `sim bots … companion test test Testeur 1`, `PotionStock = 200`, bots de
test privés de leurs potions de vie : le joueur passe en ville, Geidrond ouvre la boutique de Darryl 12 s après, vend
30 objets, achète 198 Medium Life Potion et repart vers son maître (9/9, 0 erreur). Avec assez de potions, aucune
course : le point est « NOT RUN ». La réparation d'un compagnon n'a pas été vue en jeu (couverte
par le scénario du moteur).

Remise à zéro des bots (16 décembre 2026). `sim bots … reset` 7/7 : compagnon engagé refusé, Muthyn remis à zéro et
remplacé, `all` sans `confirm` sans effet, puis 98 bots remis à zéro et remplacés par de nouveaux personnages, le
compagnon gardé ; en base, 99 personnages marqués supprimés. `ResetLevel = 5`, `MaxLevel = 3`, 20 bots, 9 min : les bots
de la réserve au niveau 5 ou plus écartés à l'entrée, puis Reihaesos, Huzym et Hiazuthhod remplacés après avoir atteint
le niveau 5 (aussitôt, ou à la fin du combat) ; 0 erreur.

Bots sans terrain de chasse, fuites répétées et ventes étalées (17 décembre 2026) : mêmes 20 bots de départ, 30 min, une
passe par version. La dernière ligne réunit les trois lots du 17 décembre, mesurés ensemble.

| Version | Victoires | Bots avec au moins une victoire | Morts | Expérience | Tour d'IA le plus long |
|---|---|---|---|---|---|
| avant | 1122 | 11 | 1 | 266 257 | 1290 ms |
| recherche élargie et longs trajets, sans éviter les monstres | 2038 | 16 | 15 | 499 827 | 1038 ms |
| les trois lots | 1767 | 17 | 7 | 418 818 | 214 ms |

Les quatre DragonScion (niveaux 5 à 9), qui n'avaient jamais de proie, rejoignent à pied ou par portail des terrains du
continent humain ; pendant l'essai, deux d'entre eux gagnent deux combats chacun. Ils arrivent sans argent ni réserve de
potions et restent fragiles : 6 des 7 morts sont les leurs. 0 erreur ; `sim bots` 18/18 ; 423 tests ArchCore, 119 tests
ArchBot.

Quêtes du journal et premières pièces d'armure (17 décembre 2026), 30 min par passe, mêmes bots de départ.

| Jeu de bots | Version | Quêtes rendues | Pièces achetées | Victoires | Morts |
|---|---|---|---|---|---|
| 20 DragonScion, niveaux 1 à 10 | avant | 18 | 2 | 39 | 34 |
| 20 DragonScion, niveaux 1 à 10 | ce lot, 1re passe | 80 | 15 | 218 | 16 |
| 20 DragonScion, niveaux 1 à 10 | ce lot, 2e passe | 79 | 12 | 234 | 14 |
| 20 bots de toutes races, dont 4 DragonScion | avant | 37 | – | 2089 | 5 |
| 20 bots de toutes races, dont 4 DragonScion | ce lot | 46 | – | 1791 | 8 |

Les deux passes de DragonScion concordent. Quêtes rendues et achats montent pour presque tous ; les victoires restent
très inégales : quatre bots en font 85 % puis 74 %, et ce ne sont pas les mêmes d'une passe à l'autre. Les bots de niveau 1
à 4 gagnent donc surtout quand ils arrivent vivants sur le continent humain. Dans la population ordinaire, 14 % de
victoires en moins et 4 % d'expérience en moins sur une seule passe de chaque version : le nombre de victoires d'un même
bot varie du simple au double entre deux passes, cet écart n'est donc ni expliqué ni écarté. Aucune purge n'a eu lieu
(Disentangle s'apprend au niveau 56) : elle n'est vérifiée que dans le moteur. `/bot stats` relève 2,3 à 3,3 % d'un cœur et
287 Mo au plus pour le serveur. 0 erreur ; `sim bots` 18/18 ; 425 tests ArchCore, 126 tests ArchBot.

Bots DragonScion (17 décembre 2026), 30 min par passe. « Intermédiaire » : même règle de distance, calculée dans le tour
d'IA et avec 60 000 cases par trajet au lieu de 150 000.

| Jeu de bots | Version | Victoires | Morts | Recherche la plus longue |
|---|---|---|---|---|
| 20 DragonScion, niveaux 1 à 10 | avant | 36 | 19 | 33 ms |
| 20 DragonScion, niveaux 1 à 10 | intermédiaire | 157 | 18 | 628 ms |
| 20 DragonScion, niveaux 1 à 10 | ce lot | 39 | 34 | 6,5 ms |
| 20 bots de toutes races, dont 4 DragonScion | avant (trois lots) | 1767 | 7 | 18 ms |
| 20 bots de toutes races, dont 4 DragonScion | ce lot | 2089 | 5 | 5,6 ms |

Sur une population de DragonScion seuls, le gain n'est donc **pas démontré** : les 157 victoires de la passe intermédiaire
viennent surtout de quatre bots, et la passe suivante retombe au niveau d'avant. Les bots vont maintenant au bon endroit
(par Tulan), mais plus de la moitié des morts ont lieu en route. Dans la population ordinaire, les quatre DragonScion font
21 victoires et 3 morts, contre 4 victoires et 6 morts.

Ils perdent leurs combats par manque d'équipement : au niveau 9-10, environ 3,5 potions par victoire, contre moins de 0,1
pour les autres bots. Ils portent leurs armes de départ et peu ou pas d'armure, et ce que donnent les monstres du continent
humain n'est en général pas pour eux. La recherche de trajet (150 000 cases au plus) prend jusqu'à 129 ms, une fois par voyage.
0 erreur ; `sim bots` 18/18 ; 424 tests ArchCore, 123 tests ArchBot.

Options à déclenchement (17 décembre 2026) : essai dirigé, Thaecy (arc, niveau 9) a dans son sac des Shadow Bracers
aux options différentes des siennes (vitesse d'attaque +4 %). La version d'avant ne change rien ; la
nouvelle lui fait porter celles qui ont 12 % de chance de changer un coup reçu en PV (+13,6). Un arc qui blesse (8 % de
chance, 100 dégâts par seconde) n'est pas pris : le sien, avec Damage +12 et All Elemental Attacks +8, frappe plus fort.
20 bots pendant 30 min dont 7 anciens de niveau 20 à 26 : 1398 victoires, 1 mort, aucune pièce échangée sans fin,
0 erreur. `sim bots` 18/18 ; 423 tests ArchCore, 122 tests ArchBot.

Fuites répétées (17 décembre 2026) : en monde simulé, un bot entre deux monstres trop durs et un faible part après trois
fuites, sans mourir, et gagne 119 combats en 30 min ; le même sans `LearnFromDeaths` reste là et en gagne un. Sur le serveur, la règle ne s'est pas déclenchée en deux essais de
30 min (20 bots chacun, l'un dans la zone la plus dure) : aucun bot n'y a fui trois fois au même endroit sans gagner
entre-temps. Elle n'a donc rien dérangé, mais son effet n'est vu qu'en simulation.

Prudence et bots enfermés (16 décembre 2026) : mêmes bots de départ (copie d'une vraie population), même durée (30 min),
une seule passe par version, donc des ordres de grandeur.

| Jeu de bots | Version | Victoires | Morts | Expérience |
|---|---|---|---|---|
| 20 bots, niveaux 5 à 26 | avant | 666 | 2 | 179 160 |
| 20 bots, niveaux 5 à 26 | après | 1122 | 1 | 266 257 |
| 7 bots de niveau 20 à 26, zone où ils mouraient le plus | avant | 430 | 1 | 212 859 |
| 7 bots de niveau 20 à 26, zone où ils mouraient le plus | après | 603 | 1 | 283 299 |

Les morts sont trop rares en 30 min pour mesurer leur baisse. Le gain vient surtout des bots enfermés : Vucurnox,
Mikrialaek, Leibrad et Kreiarn, immobiles avant, repartent dans les 25 premières secondes. Une première version, qui
fuyait plus tôt sans contrôler le trajet, laissait des bots arrêtés en cours de mesure : d'où la correction de la fuite.
0 erreur ; `sim bots` 18/18 ; 422 tests ArchCore, 115 tests ArchBot.

Achat d'équipement des compagnons (16 décembre 2026) : `sim bots … companion test test Testeur 1`, Geidrond (niveau 6)
avec une Short Sword et sans arme de rechange : 15 s après l'arrivée du joueur près de Shorty, il achète une Mace (2000)
et la porte (9/9, potions en nombre : course chez Darryl « NOT RUN »). Dans un autre essai, monté en niveau, il achète
une Slaymore (6000) et la porte. 20 bots, 10 min : 3 pièces achetées (Krishaegu, Cadamern), 233 victoires, 0 erreur.
`sim bots` 18/18 ; 422 tests ArchCore, 106 tests ArchBot.

Options et sertissages (15 décembre 2026, 20 bots, 10 min) : 45 changements d'équipement, chacun un gain, 0 erreur ;
deux changements sur une même partie pour Shithia seulement (torse et jambes), des gains successifs. Au niveau 6, Shithia,
Cybrudrun et Kretyth portent les pièces de la récompense de palier (niveau d'objet 1, runes serties : +17 à +35 au
torse, +18 au casque). Essai dirigé : Zeidrirn a cinq Mace du même modèle aux options différentes (Attack Rating +2
portée, aucune, Attack Rating +5, Damage +10, Damage +8 avec All Elemental Attacks +4) et porte la dernière (+27.6),
la plus forte. `sim bots` 18/18 ; 422 tests ArchCore, 104 tests ArchBot.

Caractéristiques selon la classe (15 décembre 2026, 20 bots, 10 min) : 38 changements d'équipement, chacun un gain
(par exemple « Huzym s'équipe (partie 10, …, valeur +4.8) », puis +2.1 et +0.9 sur la même partie), aucune pièce
remise après avoir été ôtée ; 5 achats d'équipement (Mace chez Shorty, Light Crossbow chez Shakil, Ascetic's
Breastplate et Culet chez Clyff) ; 0 erreur. `sim bots` 18/18.

Pont Claude (14 décembre 2026, aucune clé sur le poste : fausse API locale sur 127.0.0.1, `ArchBot.Claude.BaseUrl`).
`sim bots` 18/18 : le compagnon Geidrond (chevalier humain, niveau 6) chuchote la réponse de la fausse API au
message libre ; la requête reçue porte `x-api-key`, `anthropic-version: 2026-10-21`, la bêta de repli,
`claude-opus-5-5`, `max_tokens` 2048, effort `low`, `fallbacks: "default"` et le prompt « Tu es Geidrond, chevalier
humain de niveau 6… ». Deux messages enchaînés : deux requêtes de 3 puis 5 messages (joueur, bot, joueur…), le second
parti après la réponse au premier. API injoignable : deux nouvelles tentatives, « réseau : … » au journal, puis l'aide
des commandes chuchotée (18/18). Pont désactivé (configuration de test d'origine) : 18/18, 0 erreur.

Parchemins de voyage (20 bots, 10 min) : 12 parchemins lus par 8 bots (Passport pour aller au village, Roundtrip
Passport quand le bot chassait là), 5 retours au terrain par l'aller-retour (Huzym, Hiazuthhod, Thaepeim) ; Thaepeim
rend « The Human Village » puis « The Chief's Pain » à Rembrandt et prend « The Lost Anchor », chaque fois par un
aller-retour (quelques secondes au village au lieu de 20 000 unités de marche) ; Ozir lit un Passport et vend son
butin chez Darryl. 0 erreur ; `sim bots` 16/16 ensuite.

Recettes au-delà du niveau 1 (20 bots ; 3 019 quêtes à la portée des bots, les 7 au-dessus du niveau 5 écartées).
Essai dirigé : Ozir (humain, niveau 27 puis 34), quête « To Become a Wolf » (Wolf Potion, Alchemy niveau 3) donnée
en base, Alchemy posée au niveau 2 à 185 d'expérience. Il apprend Collection Skill chez Lariat, achète couteau et
chaudron chez Mary, la recette d'entraînement Deer Potion chez Exerion, récolte (Raw Meat, Leather, Tooth, Organ),
fabrique une Deer Potion (Alchemy niveau 3), achète la recette Wolf Potion (1000), récolte ses matériaux, échoue deux
fois puis fabrique la Wolf Potion et rend la quête à Lariat ; 0 erreur. Deux défauts vus et corrigés en route : la
quête était abandonnée après 45 minutes de récoltes sans fabrication (l'expérience de récolte compte désormais), et
la recette d'entraînement restait celle déjà apprise même quand le butin tiré au hasard ne la nourrissait pas (celle
à laquelle il manque le moins passe d'abord). Au niveau 27, les monstres des matériaux (niveau 34) étaient trop forts
: la quête, donnée en base, n'aurait pas été proposée. `sim bots` 16/16 ensuite.

Population selon l'heure (20 bots, 14 min, `PopulationByHour` à 100 % jusqu'à 02 h puis vers 0 % à 03 h) : la
population visée passe de 20 à 19, 18, 17 puis 16 à 02h01, 02h04, 02h07 et 02h10 ; à chaque pas un bot au calme se
déconnecte (Cybrudrun, Kretyth, Hymloshoul, Shithia) ; 288 victoires, 0 erreur. `sim bots` 16/16 ensuite, sans horaire.

Objets cuisinés ou distillés (20 bots, 15 min, puis des essais dirigés) : 3 026 quêtes à la portée des bots. Ozir,
Huzym et Kretyth (humains, niveau 11, « Show What You've Got » en cours) achètent la laitue, apprennent Collection
Skill chez Iva, puis Cooking (500 or) et la recette Soup of Attack (500) chez Leona et achètent les Cooking Tools ;
Peban et Zeidrirn (niveau 15, « Making Potion ») apprennent Alchemy (1000) et la recette Deer Potion (500) chez Jeriad
et achètent l'Alchemy Cauldron. Les monstres des matériaux étant à 20 000 – 30 000 unités, les matériaux ont été
donnés à Ozir et Peban pour la suite : Soup of Attack cuisinée et quête rendue par Ozir à Leona, Deer Potion
distillée par Peban ; Zeidrirn récolte lui-même ses matériaux (deux échecs de fabrication à 70 %). Peban ne rendait
pas sa quête : une autre quête remplie plus ancienne, au PNJ injoignable, passait toujours avant ; corrigé (remise
au plus proche, course abandonnée mise de côté), Peban rend alors « Making Potion » à Jeriad. 0 erreur ;
`sim bots` 16 PASS sur 16.

`cargo test --workspace` dans ArchCore `6b1bf96` patché : 366 tests du serveur (dont 1 de l'adaptateur :
expérience cumulée en 64 bits) et 11 d'`archcore-net` passent, plus les 48 d'ArchBot compilés dans l'espace de
travail.
