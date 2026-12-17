# Architecture et fonctionnement de l'IA

## Deux couches

```text
┌──────────────────────────────── archcore (exécutable) ───────────────────────────────┐
│  net.rs ─ world/ (WorldState, Player, combat, presence, loot, skills, party, …)       │
│     ▲ fonctions existantes                      │ état du monde                         │
│     │                                           ▼                                       │
│  ┌──┴──────────────── archcore/ (adaptateur ArchBot, compilé par #[path]) ───────────┐ │
│  │ manager.rs  boucle d'IA (tâche tokio), population, tranches de bots, métriques     │ │
│  │ lifecycle   comptes + personnages (create_bot), admit/enter_world, remove_player   │ │
│  │ perception  WorldState → Perception       actions  Action → fonctions d'ArchCore  │ │
│  │ chat.rs     /bot, chuchotements, /p        persistence  table archbot_character    │ │
│  └────────────────────────┬──────────────────────────────▲───────────────────────────┘ │
└───────────────────────────┼──────────────────────────────┼─────────────────────────────┘
                            │ Perception                   │ Vec<Action>
                  ┌─────────▼──────────────────────────────┴─────────┐
                  │  archbot (crate pure, sans dépendance à ArchCore) │
                  │  ai::Brain::think — machine à états              │
                  │  movement (A*, lissage, blocage)  combat (cible, │
                  │  survie, classes)  party  commands  population   │
                  │  diagnostics::Metrics  config::BotConfig          │
                  └──────────────────────────────────────────────────┘
```

- La crate `archbot` ne connaît ni paquets, ni base, ni `WorldState`. Elle est synchrone, déterministe à
  graine égale, et testée dans un monde simulé (`tests/`).
- L'adaptateur est le seul à toucher ArchCore. Il est compilé **dans** la crate `archcore` (déclaration
  `#[path = "../../../modules/ArchBot/archcore/mod.rs"] mod archbot;` dans `main.rs`, sous la feature
  `archbot`) : il a accès aux fonctions `pub(crate)` du serveur sans qu'ArchCore devienne une bibliothèque.

## Un bot est un joueur

Un bot est un `Player` ordinaire de `WorldState`, inséré par `world::admit` (la partie de `GAME_ENTER` qui
charge le personnage) puis `world::enter_world`, sur une `SessionHandle::detached` : une session sans
connexion TCP, dont les envois sont sans effet. Conséquences :

- **visibilité** : `presence::refresh` le montre aux joueurs des secteurs voisins comme n'importe qui ;
- **combat, expérience, butin, groupe, sauvegarde** : les fonctions du serveur ne font aucune différence ;
- **coût** : aucun paquet n'est construit pour lui (court-circuit dans `send`/`send_plain`), aucun
  chiffrement, aucune tâche réseau.

## Un tour d'IA (`manager::Manager::tick`)

1. Verrou du monde (comme la boucle de combat d'ArchCore), puis verrou du gestionnaire.
2. Bots disparus du monde oubliés ; horaire (`PopulationByHour`) : la population visée devient la part de la
   référence prévue pour l'heure locale, glissant d'une heure à la suivante (`population::schedule_percent`) ;
   population : une entrée au plus par `SpawnIntervalMs` tant que la population visée n'est pas atteinte, les
   bots en trop se déconnectant au calme ; rotation (un départ par tour au plus) ; invitations de groupe
   reçues par des bots acceptées.
3. Les bots sont répartis en tranches de `BotsPerTick` : chaque tour, une tranche pense. Un bot sans vrai
   joueur à `FarFromPlayersUnits` ne pense qu'un tour sur `FarTickDivisor`.
4. Pour chaque bot de la tranche : `perception::build` (copie des données utiles : soi, monstres à
   `ScanRadius` avec leurs agresseurs réels, joueurs, objets au sol, compétences connues avec leurs valeurs
   réelles, maître), `Brain::think`, puis `actions::execute` pour chaque action.
5. Métriques : durée du tour (dernier, moyenne, EMA, maximum), bots par état, actions par nature.

Les actions passent par les mêmes chemins que les paquets du client : `presence::run_to`,
`combat::start_attack` (portée, cadence anti-triche), `skills::start_cast` (tous les contrôles),
`recovery::use_item`, `loot::on_item_packet`, `party::on_management` avec un paquet reconstruit,
`combat::resurrect`, `equipment::equip`, `skills::learn/upgrade`. **Un bot ne contourne aucune règle.**

## Le cerveau (`archbot::ai::brain`)

Priorités d'un tour, de la plus haute à la plus basse :

| Priorité | Décision |
|---|---|
| mort | `Dead` → après `ResurrectDelaySeconds`, `Resurrecting` → `Action::Resurrect` (relancée toutes les 5 s) ; la mort est retenue (voir « Prudence » plus bas) |
| fuite | attaqué sans munition (archer : ses attaques ne partent pas), vers le marchand qui en vend s'il est connu ; ou PV < `FleeHpPercent` (ou combat en train de se perdre, sous 60 % de PV), attaqué, et sans potion / en surnombre / face à plus fort : `Fleeing` vers le refuge (ancrage à moins de 8000) ou à l'opposé des menaces par bonds de 3500 ; 3 s sans agresseur → `Recovering` ; remonté à `RestUntilPercent` par ses potions, il fait face |
| potions | en combat (ou mana) sous les seuils, 2,5 s entre deux |
| combat | riposte à qui frappe (le plus proche, puis le plus faible) ; sinon selon le mode : autonome → cible éligible (fenêtre de niveau, pas déjà engagée par un autre joueur hors groupe, la plus proche avec un coût par écart de niveau et par monstre de plus à affronter, `MaxPack` au plus à la fois) ; compagnon → défensif (qui attaque le maître, puis sa cible), offensif (+ monstres à 1500 du maître), passif (rien, sauf ordre `attack`). En combat : soin (soi ou un allié à portée, le plus blessé d'abord), sinon compétence offensive réelle (prête, payable, à portée), sinon renforcement s'il reste la moitié des PM ; placement au bout de la portée pour les classes à distance, `Attack` |
| cible morte | victoire comptée, terrain de chasse recentré ici |
| butin | avant d'engager un nouveau monstre : objets dont le bot a le droit (propriété 30 s), à `PickupRadius`, sinon marche jusqu'à eux ; 15 s au plus, puis pause de 20 s |
| progression | hors combat : `EquipUpgrades` toutes les 30 s (un objet n'est pris que s'il dépasse tout ce qu'il ôterait, l'autre main comprise pour une arme à deux mains), `LearnSkills` toutes les 60 s s'il a des points |
| soutien | au calme : soin du plus blessé (le bot sous le seuil de sa classe, un allié sous 60 % de PV : membre du groupe ou maître), puis renforcement manquant (sur soi, sur un allié à 1500 unités au plus, ou de groupe s'il manque à un membre dans la zone), en gardant 30 % des PM ; arrêt puis incantation (un déplacement l'interromprait), rien d'autre tant qu'elle dure ; un allié hors de portée est rejoint (3000 unités au plus pour un soin) ; même compétence sur la même cible pas avant 2 s (soin) ou 8 s (renforcement) plus l'incantation |
| portail | autonome, au calme : terrain choisi par un itinéraire par portail (voir plus bas) → marche jusqu'au portail de départ ; à 1200 unités, arrêt puis `Action::UsePortal` ; à l'arrivée (4000 unités du point d'arrivée au plus), marche vers le portail suivant de l'itinéraire s'il en reste un, sinon voyage à pied vers le terrain ; sans arrivée après 6 s, ou portail injoignable trois fois, terrain écarté dix minutes |
| réparateur | autonome, au calme, avant le marchand : un objet porté sous `RepairBelowPercent` de sa durabilité, de quoi payer la réparation (sans la taxe) et une place dans le sac → course chez le réparateur proposé par l'hôte, comme chez le marchand ; à 450 unités, `Action::Repair` ; 5 min entre deux courses de réparation (délai propre, distinct de celui du marchand) |
| équipement | autonome, hors combat : `Perception::gear` (marchand le plus proche qui vend en or une pièce meilleure que celle portée, prix taxe comprise), de quoi payer, deux places dans le sac, à `MaxTravelUnits` au plus, un passage tous les quarts d'heure → avant la réparation, course jusqu'au marchand ; à 450 unités, `Action::BuyGear` puis `EquipUpgrades` |
| marchand | autonome, au calme : potions de vie au quart de `PotionStock` ou moins (et de quoi en racheter cinq), munitions de son arme au quart de `AmmoStock` ou moins (marchand qui en vend, de quoi en payer cent, une place dans le sac), ou sac presque plein (2 places au plus) d'au moins 3 objets sans usage → course chez le marchand proposé par l'hôte : plus de nouvelle proie (riposte seulement), trajet par étapes comme un voyage ; à 450 unités, `Action::Shop` (vente, puis achat des potions et des munitions par l'hôte), retour au terrain de chasse ; 10 min au plus, 5 min entre deux courses, abandon après trois étapes manquées |
| quête | autonome, au calme : quête de chasse ou de messager remplie (et une place dans le sac) → course chez le PNJ le plus proche qui la reprend, avant le marchand ; moins de `MaxQuests` quêtes en cours et une place dans le sac → après le marchand, course chez le PNJ qui en propose une (pas une quête déjà en cours) ; à 450 unités, `Action::AcceptQuest` / `Action::CompleteQuest` ; 20 s entre deux courses de quête, une quête prise ou rendue sans effet laissée de côté dix minutes ; quête non remplie depuis 45 min → `Action::AbandonQuest` (pas reprise avant deux heures). Les monstres qu'une quête demande passent devant les autres (−3000 au score) et comptent même sous la fenêtre de niveau (début d'une suite de quêtes) ; s'il n'y en a pas par ici, voyage vers le point d'apparition le plus proche de l'un d'eux |
| achat de quête | autonome, au calme : quête en cours dont seul manque l'objet à rapporter, vendu en or (`QuestView::purchase` : marchand le plus proche, coût prévu taxe comprise), de quoi le payer et une place dans le sac, marchand à `MaxTravelUnits` au plus → avant le ramassage, course jusqu'au marchand ; à 450 unités, `Action::BuyForQuest` (la boutique rejouée, par piles) ; manqué, l'achat de cette quête attend dix minutes |
| ramassage | autonome, au calme : quête en cours qui demande un objet à prendre sur un objet du monde (`QuestView::gather`, à `MaxTravelUnits` au plus) et une place dans le sac → après le marchand, avant une nouvelle quête, course jusqu'à l'objet du monde ; à 450 unités, `Action::GatherQuest` (op 11 rejouée par l'hôte, un exemplaire) puis 5 s sur place (barre du client) ; 2 s entre deux ramassages ; douze ramassages d'une même quête en dix minutes → objet laissé de côté dix minutes |
| repos | PV < `RestHpPercent` sans agresseur : immobile jusqu'à `RestUntilPercent` (régénération du serveur) |
| course de compagnon | compagnon qui suit son maître (`Follow`, pas `Stay`), au calme, maître vivant et hors combat, `CompanionErrands` : réparation, marchand, puis achat d'équipement (`CompanionBuyGear`) aux mêmes seuils qu'un bot autonome, seulement si la boutique est à 3000 unités du maître (`COMPANION_SHOP_RANGE`) et à 4500 de lui-même (l'hôte ne lui propose que celles-là, revues toutes les 15 s) ; marche jusqu'à elle, à 450 unités `Action::Shop`, `Action::Repair` ou `Action::BuyGear` (puis `EquipUpgrades`), puis reprend le suivi ; abandonnée si le maître s'éloigne à plus de 4500 unités de la boutique, disparaît ou meurt, ou au bout de 3 min |
| mode | compagnon : suivi en formation (arc derrière le maître), `Stay` ; autonome : exploration |

Une cible dont les PV ne baissent pas en 25 s est écartée 90 s (cible inaccessible).

### Bot enfermé (`pathfinding::way_out`)

Le serveur fait marcher un personnage en ligne droite, obstacles compris : une poursuite, une fuite ou une téléportation
peut laisser un bot debout sur du sol bloqué ou dans une poche fermée (moins de 2000 cases accessibles), d'où aucun
chemin ne part. Quand un chemin manque, ou si le sol sous ses pieds est bloqué, le bot cherche (toutes les 10 s au plus)
la case la plus proche d'une région ouverte, à 60 cases au plus, la rejoint en ligne droite et oublie son terrain de
chasse ; le journal dit « … était enfermé en … : il rejoint le sol libre en … ». Une fuite choisit d'abord un trajet
dégagé de bout en bout. Avec `ArchBot.Debug`, le journal donne chaque minute l'état de chaque bot (but, terrain, voyage,
cases accessibles, terrains proposés).

### Prudence (`archbot::combat::caution`)

Avec `ArchBot.LearnFromDeaths`, un bot autonome tire une leçon de chaque mort (la sienne, ou celle d'un membre du groupe
de bots qu'il mène) :

- **Lieu évité** : 4000 unités autour de la mort, 15 minutes, puis le double à chaque mort au même endroit (2 heures au
  plus, 16 lieux). Aucun terrain de chasse, aucun trajet en portail ni aucun coin de quête n'y est choisi. Le terrain
  en cours est oublié s'il est là, le voyage en cours est écarté dix minutes, et un autre terrain est cherché dès la
  résurrection.
- **Fuites répétées** (`Caution::fled`) : trois fuites en vingt minutes à moins de 4000 unités l'une de l'autre, sans cinq
  victoires de suite depuis la dernière, valent une mort : lieu évité, un cran de plus, autre terrain cherché aussitôt.
  Une fuite en voyage, pendant une course ou sans munition ne compte pas.
- **Cran de prudence** (4 au plus) : la fenêtre de niveau des proies descend d'un niveau et le bot accepte deux monstres
  de moins à la fois (au moins un). 40 victoires de suite ou un niveau gagné enlèvent un cran.
- **Meute** (`MonsterView::pack`, réglée par `ArchBot.MaxPack`, même sans mort) : la cible et les monstres qui
  attaqueraient d'eux-mêmes (`PreemptiveRange` de leur IA, 200 unités de marge) un bot venu se placer à portée d'arme.
- **Combat perdu** (`Pulse`) : sur les 8 dernières secondes, PV nets perdus par le bot (potions comprises) et PV perdus
  par ses agresseurs ; s'il doit tomber avant eux, il fuit sans attendre `FleeHpPercent`. Beaucoup de monstres courent
  plus vite qu'un personnage (580 à 620 unités par seconde contre 500) : fuir à 20 % de PV arrive trop tard.

Un bot loin des vrais joueurs ne pense qu'un tour sur `FarTickDivisor` ; blessé en combat (sous 80 % de PV), il pense à
chaque tour, sans quoi ses potions et sa fuite attendaient jusqu'à 2 s.

## Navigation (`archbot::movement`)

ArchCore n'a pas de NavMesh et fait marcher les personnages en ligne droite ; le client contourne lui-même
les obstacles. Un bot n'a pas de client : il planifie sur la grille des segments de 400 unités
(`map.is_blocked`) avec un **A\*** à 8 voisins (sans coupe de coin), borné à 3000 nœuds, puis lisse le
chemin par visée directe (traversée exacte des cellules, Amanatides–Woo). Le serveur avance le bot jusqu'à
chaque point de passage. Une position qui n'avance plus pendant 3 s avec une destination est un
**blocage** : replanification (3 au plus), puis abandon du but. Les buts d'exploration sont tirés dans un
disque autour du point d'ancrage, dont le rayon grandit (×1,5 par exploration sans proie, ×6 au plus) jusqu'à
ce qu'un monstre soit tué : le lieu devient le **terrain de chasse**, centre des explorations suivantes.

**Terrains de son niveau** (`ArchBot.HuntingGrounds`). L'adaptateur range une fois, au premier tour, les points
d'apparition des monstres ordinaires qu'on peut attaquer en cases de 3000 unités ; chaque case compte les niveaux
des monstres de son bloc de 3 × 3 cases (`archcore/grounds.rs`). Pour chaque bot autonome, à chaque niveau gagné et
chaque minute, il propose au moteur (`Perception::hunting_grounds`) les douze terrains les plus proches, à
`MaxTravelUnits` au plus, qui comptent au moins six monstres de la fenêtre de niveau du bot et pas plus de monstres
plus forts que de proies ; le point proposé est un point d'apparition sur sol praticable, hors région sûre. Après
trois explorations de suite sans proie de sa fenêtre (village sûr, bot qui a monté de niveau), le cerveau part vers
le premier terrain au-delà de son rayon d'exploration, par étapes de 8000 unités au plus (chacune planifiée par
l'A\*) ; à l'arrivée, le terrain devient son centre de chasse. Au-delà de 8000 unités, le trajet entier est cherché au
départ (`pathfinding::route` : A\* à heuristique pondérée, 150 000 nœuds au plus) et suivi par étapes de 15 cases, pour
contourner le relief. Une case où se promènent ou frappent des monstres agressifs trop forts pour le bot
(`Terrain::threatened`, recensés par `grounds::Threats` : rayon de promenade plus portée d'attaque autour de leur point
d'apparition) coûte `THREAT_COST` fois plus cher : le trajet fait un détour quand il en existe un, et passe quand même
s'il n'y a pas d'autre chemin. Sans trajet trouvé, un terrain à plus de 24 000 unités (`BLIND_TRAVEL`) est écarté tout
de suite avec ses voisins à 12 000 unités ; plus près, le bot avance au plus droit.
Trois étapes sans chemin ou bloquées : le terrain est
écarté dix minutes et le bot chasse là où il est. Chaque départ est écrit au journal et compté dans `/bot stats`.

**Recherche élargie.** Quand aucun terrain ne convient à `MaxTravelUnits` ni par portail, ou au bout de dix explorations
sans proie et sans itinéraire par portail, l'adaptateur cherche plus loin : terrains jusqu'à cinq fois `MaxTravelUnits`
(`FAR_TRAVEL`) **à pied, obstacles contournés**, premier portail à 60 000 unités au plus, six trajets au plus (`MAX_PORTAL_HOPS`), en passant au besoin par
une zone de combat entre joueurs, jamais choisie comme arrivée. C'est la sortie du continent des DragonScion (aucun
monstre attaquable des niveaux 2 à 17) : village de départ, Stol, arène de guilde, puis une grande ville, sans rien
payer. Un groupe de bots dont le chef n'a aucun terrain à pied se sépare, puisque son chef ne prend pas de portail.

Ces distances viennent d'un parcours de la carte des segments depuis l'arrivée de chaque portail (`grounds::Walks`). Un
parcours prend plus de cent millisecondes : il se fait dans un fil à part, quatre à la fois au plus, une seule fois par
départ (cases de 2000 unités, 200 gardées ; le relief ne change pas). Tant qu'une distance manque, rien n'est proposé et la
recherche est refaite deux secondes plus tard. Un bot déjà en route n'en lance pas. `PortalRoute::on_foot` porte la
distance jusqu'au cerveau, qui compare ainsi de vraies longueurs.

**Terrains sans proie.** Les créatures de siège (`monster_spawn.siege_war`), absentes hors des sièges, ne comptent ni comme
terrain ni comme danger. Par sécurité, un terrain proposé où aucune proie ne s'est montrée avant le départ suivant est
écarté dix minutes (`BrainStats::empty_grounds`).

**Soutien** (`ArchBot.HealAllies`, `ArchBot.Buffs`, `src/combat/support.rs`). L'adaptateur décrit chaque compétence
apprise : soin (`point.hp`, `percent.hp`), « sur un ami » (dizaines du champ `target`), de groupe (zone 303, rayon
`area_r`), renforcement (amie, à durée, avec un effet réel : modificateurs, états ou purge répétée ; un sort à durée
sans aucune colonne d'effet, comme Invincible State, est écarté), famille de l'effet (`skill_classify_id`). Il donne
aussi les effets durables portés par le bot et par chaque joueur vu, avec leurs PV : un renforcement n'est relancé
que si son effet (ou un effet de sa famille) manque. Les règles restent celles du serveur : portée d'un ami (refus
au-delà), membres du groupe dans la zone, coût, relance.

**Parchemins de voyage** (`ArchBot.TravelScrolls`, `archcore/scrolls.rs`). `Perception::scrolls` compte les
parchemins de retour au village (« Passport », sous-types 0 et 3) et d'aller-retour (« Roundtrip Passport ») du sac,
le village où ils mènent (`travel::home_village` : point de résurrection de la région de rattachement le plus proche)
et l'endroit où ramène l'aller-retour lu. Le cerveau (`scroll_wanted`, hors combat) lit, pour une course à plus de
15 000 unités dont le village est au moins trois fois plus près, un aller-retour s'il chasse là (sinon un retour au
village) ; la course finie, le voyage vers son terrain passe par le retour de l'aller-retour (`Action::ScrollBack`,
AGPMITEM op 6) quand son point est près du terrain. `Action::TownScroll` envoie AGPMITEM op 3 comme le client :
`recovery::use_item` et `travel::use_scroll` appliquent combat, zones, régions, restrictions, monture et métamorphose.
Sans téléportation au bout de 8 s, plus de parchemin pendant dix minutes. Les parchemins ne se vendent pas en EP8 :
ils tombent des monstres (groupe 18) et le bot ne les revend jamais.

**Portails** (`ArchBot.Portals`, `archcore/portals.rs`). L'adaptateur recense au premier tour les trajets du client :
depuis chaque objet portail d'un point, vers les points de ses groupes visés qui ont une arrivée ; points des
châteaux, de retour seul et (sauf recherche élargie) des zones de combat entre joueurs écartés. Avec les terrains de chasse (à chaque niveau et
chaque minute), il propose à chaque bot autonome jusqu'à trois itinéraires (`Perception::portal_routes`) : un premier
portail à 20 000 unités au plus, puis jusqu'à deux trajets de plus (`PortalRoute::then`), chaque
portail suivant à 8000 unités au plus de l'arrivée précédente (les enchaînements sont calculés une fois au
recensement) ; tous admettent sa race aux deux bouts, la dernière arrivée est à plus de 10 000 unités du bot, et le
terrain est celui de son niveau le plus proche de cette arrivée (20 000 au plus), un itinéraire par terrain. Les
itinéraires sont les plus courts à pied, couche par couche (2000 unités comptées par trajet de plus). Le cerveau en
prend un, le moins long à pied (marche jusqu'au premier portail, entre les trajets et de la dernière arrivée au
terrain, `MaxTravelUnits` au plus) et payable avec 30 % de marge pour la taxe, quand aucun terrain n'est joignable à
pied ou que la marche serait au moins 1,5 fois plus longue ; à chaque arrivée, `PortalRoute::next_leg` donne la
suite. `Action::UsePortal` rejoue les paquets
du client (0x31 : demande op 4, puis trajet op 0 avec le nom du point) ; portée, race, combat, prix et taxe restent
ceux du serveur.

**Réparateurs** (`ArchBot.Repairs`, `archcore/repairs.rs`). L'adaptateur recense au premier tour les PNJ de
réparation (fonction 17 : forgerons, éleveurs) et propose à chaque bot autonome le plus proche (`Perception::repairer`) ;
`SelfView::gear_condition` est la plus basse part de durabilité restante des objets portés qui s'usent, `repair_cost`
le prix de leur réparation au calcul du client. ArchCore ne réparant que les objets du sac, `Action::Repair` range
chaque objet usé, envoie la demande du client (0x34, op 0, coût taxe comprise calculé par `repair::quote`), puis le
porte de nouveau (la dague suit la rapière).

**Munitions** (`ArchBot.AmmoStock`). `SelfView::ammo` compte les flèches (arc) ou carreaux (arbalète) du sac quand
l'arme tenue en use (règle `Rules.Ammunition` d'ArchCore). Le marchand proposé est alors, s'il y en a un à portée de
voyage, le plus proche qui en vend aussi (`MerchantView::ammo_price`), jusqu'à trois fois `MaxTravelUnits` quand le
bot n'en a plus ; sans munition, le bot n'engage plus de proie et fuit qui l'attaque, vers ce marchand.

**Quêtes** (`ArchBot.Quests`, `archcore/quests.rs`). L'adaptateur recense au premier tour les PNJ de quête (fonction
27, `QuestGroupID`, un point où les aborder) et les quêtes qu'un bot sait remplir : monstres à tuer (chacun présent
dans les points d'apparition), objets à ramasser sur un objet du monde (chacun connu et abordable), objet à rapporter
laissé par un monstre demandé, ramassé, remis au départ ou vendu en or par un marchand (recensé avec ses vendeurs) ;
rien de cela pour une quête de messager. Il propose à chaque bot autonome (`Perception::quest_offer`, refait avec
les terrains de chasse) la quête du PNJ le plus proche (`MaxTravelUnits` au plus) qu'il peut prendre (niveau, race,
classe, quête précédente, journal), dont les monstres apparaissent à 30 000 unités du PNJ au plus et n'ont pas
plus de `TargetLevelAbove` niveaux de plus que lui (plus faibles, ils comptent : un bot avancé reprend les suites de
quêtes à leur début), dont les objets du monde où ramasser sont à 30 000 unités du PNJ au plus, dont l'objet à acheter a un vendeur à
`MaxTravelUnits` du PNJ au plus et un prix (marge de 30 % pour la taxe) que le bot peut payer, et qu'un PNJ reprend à
`MaxTravelUnits` au plus. `Perception::quests` donne ses quêtes de chasse en cours : remplies ou non, PNJ le plus proche qui
les reprend, coin le plus proche où chasser ce qu'il reste, objet du monde le plus proche où ramasser ce qu'il reste, marchand le plus proche où acheter l'objet qui manque ; `MonsterView::quest` marque les monstres qu'elles
demandent encore. Prise, remise (première récompense au choix) et abandon rejouent les paquets du client
(AGPMEVENTQUEST op 0, puis AGPMQUEST op 0, 2 ou 6 ; op 11 sur l'objet du monde pour un ramassage ; boutique AgcmEventNPCTrade pour un achat) : tous les contrôles restent ceux de `world/quests.rs`.
Donneurs : les PNJ de quête et les objets du monde dont le groupe donne ou reprend une quête (`quest_object`, lue
par `quests::quest_objects` au premier tour, ArchCore ne les énumérant pas) ; un objet se désigne par l'EVENT_BASE
{ type 1, numéro de l'objet, -, 27 }, champ 3 d'AGPMEVENTQUEST à 1600, à 1500 unités au plus.
Récolte : l'objet à rapporter qui ne vient pas de la quête et ne s'achète pas en or, mais que donnent les cadavres
d'un monstre présent (`product.gather` et `product.results` d'ArchCore, au niveau de compétence le plus bas), rend la
quête faisable s'il existe un PNJ « Adventurer » (événement de production, catégorie 0) et un marchand de l'outil.
L'offre exige un de ces monstres, au niveau de la compétence du bot, à 30 000 unités du donneur et pas trop fort, et
de quoi payer ce qu'il manque. `QuestView::harvest_prep` dit où obtenir la compétence (puis l'outil) et ce qu'il en
coûtera (course `Prep`, action `PrepareHarvest` : fenêtre et apprentissage AGPMEVENTPRODUCT op 0 et 2, puis achat en
boutique) ; ces monstres comptent comme proies de quête ; `Perception::corpse` donne le cadavre le plus proche que le
bot peut récolter (compétence, outil, classe, objet demandé à son niveau, réservation du serveur). Le cerveau le
récolte avant d'engager un nouveau monstre, sans agresseur : `HarvestBegin` (lancement de la compétence, qui réserve
le cadavre), 5,6 s sur place, `HarvestEnd` (AGPMPRODUCT op 2). Un cadavre tenté n'est pas repris avant 30 s.
Fabrication : l'objet à rapporter qui ne s'achète pas et ne se récolte pas, mais se cuisine ou se distille
(`product.composes`, recette sans titre, catégorie Cooking ou Alchemy) dont chaque matériau se vend en or ou se
récolte, rend la quête faisable s'il existe un PNJ de la catégorie (« Cook », « Alchemist ») et un marchand de
l'outil. `QuestBoard::needs` sépare les matériaux à acheter et à récolter ; `prep` cumule les étapes (Collection
Skill si un matériau se récolte, compétence de la fabrication et recette au même PNJ, outil) avec leur coût, refusé
si le niveau du personnage ne suffit pas. Recette au-dessus de la compétence (`TRAINING_MAX` = 5 au plus, la
compétence comptée au niveau 1 tant qu'elle n'est pas apprise) : `craft_now` lui substitue une recette
d'entraînement de son niveau (`training` : sans titre, matériaux achetés ou récoltés à son niveau de récolte, celle à
laquelle il manque le moins de matériaux à récolter, puis déjà apprise, puis la moins chère), que préparation,
récolte et fabrication traitent comme la recette de la quête ; le serveur ne vend la recette visée qu'au bon niveau.
`QuestView::progress` (expérience de la compétence de fabrication plus celle de la récolte) repousse l'abandon d'une
quête qui n'avance pas tant qu'elle change. La course `Buy` achète les matériaux manquants, `Prep`
fait les apprentissages (AGPMEVENTPRODUCT op 0, 2 puis 4 pour la recette), la récolte suit ; quand
`QuestView::craft` est vrai (tout est réuni), le cerveau envoie `CraftForQuest` toutes les 3 s au plus, hors danger :
AGPMPRODUCT op 0 { compétence, recette }, comme la fenêtre du client. Une quête remplie se rend au PNJ le plus
proche ; une course de quête abandonnée met sa quête (ou le lieu de sa préparation) de côté dix minutes.

**Marchands** (`ArchBot.Shopping`, `archcore/merchant.rs`). L'adaptateur recense au premier tour les PNJ dont la
boutique vend une potion de vie (au prix en or seul) et un point praticable où les aborder ; il propose à chaque bot
autonome (`Perception::merchant`) le plus proche qui vend une potion qu'il peut boire, avec son prix. Le nombre
d'objets sans usage du sac (`SelfView::junk_items`) exclut potions, parchemins, pierres, consommables, objets de
quête, d'événement ou de la boutique payante, montures, objets verrouillés ou proposés à l'échange, et l'équipement
meilleur que celui porté. `Action::Shop` rejoue les paquets du client (0x32 : ouverture, ventes, achats, fermeture) :
prix, taxe de la région, portée du PNJ et place dans le sac sont ceux du serveur. Les ventes s'étalent : cinq objets par
tour d'IA (`SALES_PER_TICK`), le bot restant sur place d'un tour à l'autre (`BotEntry::visit`), car chaque vente est une
écriture en base faite sous le verrou du monde ; attaqué, il passe tout de suite aux achats. L'achat prend la potion qui rend le
plus et que le bot peut boire, pour 60 % de son argent au plus.

**Équipement** (`ArchBot.BuyGear`, `archcore/gear.rs`). L'adaptateur recense au premier tour les PNJ dont la boutique
vend en or des pièces d'équipement (ni montures ni armes montées). Une pièce est meilleure si le personnage peut la
porter et qu'elle vaut plus que tout ce qu'elle ôterait (l'occupant de sa partie, l'autre main pour une arme à deux
mains) : `archbot::gear::better` additionne dégâts moyens par seconde (la vitesse d'attaque compte les coups par
minute), défenses physique et héroïque, moitié des défenses élémentaires, esquive, blocage, résistance physique, moitié
du blocage des compétences, un dixième des PV, un vingtième des PM (un dixième pour un lanceur de sorts), un cinquième
de la précision, et les caractéristiques en plus pesées selon la classe du porteur (`gear::stat_weights` : dégâts
qu'un point ajoute dans `combat::Attacker::damage_range` d'ArchCore — force 0,342 au corps à corps, dextérité 0,228 et
force 0,114 au tir, intelligence 0,41 en magie —, plus 8 PV par constitution, 5,38 PM par sagesse, précision et esquive
de la dextérité) ; à valeur égale, le niveau d'objet départage. `gear::stats` compte ce que l'exemplaire apporte
vraiment : renforcement et pierres d'esprit (`convert::effective`), options tirées, options de ses runes et options
liées, appliqués par ArchCore lui-même (`with_equipment`, `OptionCatalog::apply`) au personnage sans équipement, si
bien que la valeur d'une pièce ne dépend pas de ce qui est porté. Les options à déclenchement (`gear::Procs`) comptent à
leur effet moyen : critiques et blessures en dégâts par seconde (une blessure se renouvelle, elle ne s'empile pas),
étourdissement et coup reçu changé en PV à un point par pour cent de coups évités, régénération au prix des PV et des PM.
Pour une pièce qui n'est pas l'arme, la vitesse d'attaque et les critiques se pèsent sur le coup d'une arme ordinaire du
niveau du porteur (`gear::ordinary_hit`, 1,8 point par niveau d'après la table d'objets). Un achat demande un gain d'au moins
10 % de la valeur de ce que la pièce ôterait (`gear::worth_buying`) ; une pièce trouvée est portée au moindre gain. La
même règle sert à porter le butin (`EquipUpgrades`) et à ne pas vendre une pièce
meilleure. Pour chaque bot autonome, refait chaque minute : le marchand le plus proche qui en vend une
payable avec la moitié de sa bourse, ou 80 % pour un emplacement encore vide (`gear::share`, `Perception::gear`). `Action::BuyGear` rejoue la boutique (0x32) et achète au
plus quatre pièces, le plus grand gain de valeur d'abord, une par partie, sans deux pièces qui se gênent ni une partie pour
laquelle le sac a déjà mieux ; `EquipUpgrades` les porte aussitôt, et l'ancienne pièce devient du butin à vendre.

**Groupes de bots** (`ArchBot.BotParties`, `archcore/bot_parties.rs`, `archbot::party::form_parties`). Toutes les
30 s, l'hôte revoit les groupes puis en forme de nouveaux parmi les bots autonomes libres (hors combat, sans course
ni portail en cours, sans groupe d'ArchCore, sans fin de session dans les dix minutes, pas au repos) : le moteur les
regroupe à 5 000 unités et 3 niveaux au plus du premier choisi (le plus haut niveau), `BotPartySize` membres au plus,
un rôle absent d'abord (`party::role_of` : tank, dégâts, soutien), puis le plus proche ; le chef est le tank s'il y en
a un. Le chef invite, chaque membre accepte, par `party::on_management` (régions sans groupes, écart de niveaux,
refus et taille restent ceux d'ArchCore) ; les membres deviennent compagnons défensifs du chef (`Brain::hire`). Le chef
reste autonome, sans itinéraire en portail. Un membre part (redevient autonome là où il est, sort du groupe) quand il
n'a plus de potions ou de place dans son sac ou perd le chef de vue ; le groupe se dissout au bout de
`BotPartyMinutes`, si le chef s'en va ou s'il n'a plus de membres. Un bot sorti d'un groupe n'est pas regroupé avant
autant de temps. Les membres comptent dans la population visée (`Manager::hired` : seul le compagnon d'un joueur en
sort).

Rôles (`Brain::set_party_role`) : le chef prend celui de sa classe ; le premier membre qui connaît un soin « sur un
ami » ou de groupe devient soigneur (suivi à 1,6 fois la distance, seuil de soin d'un allié à 80 %
(`support::HEALER_ALLY_HEAL_BELOW`), pas de cible choisie, compétences offensives seulement au-delà de 50 % de PM) ;
les autres font les dégâts. Un chef tank prend d'abord le monstre qui s'en prend à un membre
(`targeting::pick_protect`) ; derrière lui, un membre « dégâts » ne frappe la cible du chef qu'une fois engagée
(`targeting::pick_after_tank`).

## Classes (`archbot::combat::classes`)

D'après le champ `Class` du modèle : combattants (1, 3) au contact, archers (2) et lanceurs (4) à 90 % de
leur portée d'attaque (les lanceurs gardent 10 % de PM en réserve). Les compétences viennent uniquement de
celles que le bot a **réellement apprises**, avec les valeurs de SKILL_CONST (portée, coût, incantation,
relance) : aucune compétence n'est inventée. L'apprentissage (`LearnSkills`) suit les arbres de maîtrise,
les points, le prix et le niveau, par `skills::learn` et `skills::upgrade` d'ArchCore.

Expérience : ArchCore la tient en 64 bits (`characters.exp` BIGINT, courbe `level_exp` de Webzen, niveaux 1 à
121, plus de 2³² points par niveau à partir du niveau 113, 10¹¹ points cumulés au niveau 120). La perception donne au moteur l'expérience du
niveau (`exp`), celle du niveau suivant (`exp_next`) et le cumul depuis le niveau 1 (`exp_total`, calculé par
l'adaptateur à partir de `level_exp`) ; le cerveau en déduit d'un tour à l'autre niveaux gagnés, expérience
gagnée et perdue (pénalité de mort), reportés dans les métriques (`u64`).

## Persistance

Les personnages des bots sont des lignes ordinaires de `characters` (compte `archbot_<nom>`), avec leurs
objets, compétences, argent, position, écrits par ArchCore au fil du jeu (expérience à chaque gain,
positions toutes les 60 s et au départ). La table `archbot_character` les marque comme bots (point
d'ancrage, compteurs). Au démarrage, la réserve est relue et les bots reprennent là où ils étaient.

## Extensions prévues par l'architecture

- Pont vers l'API Claude (`archbot::claude`, `archcore/claude.rs`, désactivé par défaut) : un chuchotement
  que `commands::parse` ne reconnaît pas part vers `POST /v1/messages` avec un prompt système tiré du bot (nom,
  race, classe, niveau, état, maître) et la conversation courte (bot, joueur). L'appel HTTPS bloquant tourne dans
  `spawn_blocking` ; la réponse revient par un canal et `Manager::tick` la chuchote. Le moteur garde tout ce qui se
  décide (prompt, corps, lecture, ligne de 400 octets, mémoire, limite horaire) et se teste sans réseau ; le
  transport est derrière la fonctionnalité `claude-http`. Le pont ne produit que du texte, jamais d'ordre : le
  cerveau n'en dépend pas.
- Nouveaux comportements : un état ou une priorité de plus dans `Brain::think`, une action de plus dans
  `Action` et son exécution dans `archcore/actions.rs`.
- Autre hôte : tout ce que le moteur demande est dans `world::Perception` / `Terrain` ; un autre serveur
  pourrait fournir sa propre perception.
