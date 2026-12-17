# Configuration

Fichier `config/archbot.conf` (créé depuis `archbot.conf.dist` au premier démarrage, dans le dossier de
configuration d'ArchCore ou `ARCHCORE_CONF_DIR`). Même syntaxe que `world.conf` : `Clé = valeur`,
commentaires `#`, textes entre guillemets. Chaque clé peut être remplacée par une variable d'environnement
`ARCHCORE_<CLÉ>` (`ArchBot.MaxBots` → `ARCHCORE_ARCH_BOT_MAX_BOTS`).

Toute valeur est **validée** au chargement (`archbot::config::BotConfig::from_pairs`) : une valeur illisible
reprend le défaut, une valeur hors bornes est ramenée dans les bornes, une clé `ArchBot.*` inconnue est
signalée ; tout est écrit dans le journal du serveur. Chaque clé est lue par le code.

| Clé | Défaut | Bornes | Effet |
|---|---|---|---|
| `ArchBot.Enable` | 1 | 0/1 | Module actif |
| `ArchBot.AutonomousBots` | 1 | 0/1 | Population de bots autonomes entretenue (mode A) |
| `ArchBot.CompanionBots` | 1 | 0/1 | `/bot hire` permis (mode B) |
| `ArchBot.MaxBots` | 100 | 0–5000 | Bots en jeu au plus, tous modes |
| `ArchBot.InitialPopulation` | 20 | 0–MaxBots | Bots autonomes visés au démarrage |
| `ArchBot.SpawnIntervalMs` | 1000 | 100–600000 | Une entrée en jeu au plus par intervalle |
| `ArchBot.MinLevel` / `MaxLevel` | 1 / 10 | 0–120 | Niveau tiré à la création (0 : niveau du modèle) ; MaxLevel aligné sur MinLevel s'il est plus bas |
| `ArchBot.ResetLevel` | 0 | 0–120 | Niveau auquel un bot autonome est remis à zéro (0 : jamais) : au calme, son personnage est supprimé et un autre prend sa place (un de la réserve sous ce niveau, sinon un nouveau de `MinLevel` à `MaxLevel`) ; un par minute au plus parmi les bots en jeu ; ni les compagnons engagés ni les bots groupés avec un joueur. Doit dépasser `MaxLevel` (sinon porté à `MaxLevel` + 1) |
| `ArchBot.Classes` | vide | TID | Modèles jouables permis (vide : tous ceux de l'écran de création) |
| `ArchBot.AllowCombat` | 1 | 0/1 | Combat contre les monstres (la riposte comprise) |
| `ArchBot.AllowLoot` | 1 | 0/1 | Ramassage du butin |
| `ArchBot.AllowProgression` | 1 | 0/1 | Équipement des meilleurs objets, apprentissage des compétences |
| `ArchBot.AllowParty` | 1 | 0/1 | Invitations acceptées, compagnon invite son maître |
| `ArchBot.PersistCharacters` | 1 | 0/1 | Personnages gardés en base et repris ; sinon marqués supprimés au départ |
| `ArchBot.AIUpdateIntervalMs` | 500 | 100–10000 | Cadence de la boucle d'IA |
| `ArchBot.BotsPerTick` | 50 | 1–5000 | Bots qui pensent par tour ; au-delà, répartis sur plusieurs tours |
| `ArchBot.ScanRadius` | 4000 | 500–20000 | Rayon de perception |
| `ArchBot.ExploreRadius` | 3000 | 0–50000 | Rayon d'exploration autour du point d'ancrage (élargi jusqu'à ×6 tant qu'aucune proie n'est trouvée, recentré sur le terrain de chasse ensuite) |
| `ArchBot.PickupRadius` | 1500 | 100–2000 | Distance de ramassage |
| `ArchBot.HuntingGrounds` | 1 | 0, 1 | Sans proie à sa mesure (trois explorations de suite), un bot autonome part à pied vers un terrain de chasse de son niveau (six monstres de sa fenêtre au moins) ; un terrain inaccessible est écarté dix minutes |
| `ArchBot.MaxTravelUnits` | 50000 | 0–1000000 | Distance au plus d'un terrain de chasse ou d'un marchand choisi (par un portail : marche jusqu'au portail plus de l'arrivée au terrain) ; un terrain jusqu'à cinq fois plus loin n'est pris que si rien ne convient plus près |
| `ArchBot.Portals` | 1 | 0, 1 | Vers un terrain de chasse, un bot autonome prend un à trois portails à la suite (six si rien ne convient autrement ; prix payés) si aucun terrain n'est joignable à pied ou si la marche serait 1,5 fois plus longue |
| `ArchBot.Shopping` | 1 | 0, 1 | Un bot autonome à court de potions, ou au sac presque plein, va chez le marchand : vente du butin sans usage, achat de potions |
| `ArchBot.PotionStock` | 20 | 0–200 | Potions de vie visées après un passage (la moitié en mana pour un lanceur de sorts) ; retour au marchand au quart |
| `ArchBot.AmmoStock` | 1000 | 0–20000 | Munitions (flèches, carreaux) visées après un passage chez le marchand pour un bot à l'arc ou à l'arbalète ; il y retourne au quart ou moins |
| `ArchBot.Quests` | 1 | 0, 1 | Un bot autonome prend des quêtes de chasse, de ramassage ou de messager auprès des PNJ, les remplit (en achetant l'objet à rapporter s'il se vend en or) et va les rendre ; les quêtes personnelles (sans PNJ : présentation du village, première armure) sont prises et rendues depuis le journal |
| `ArchBot.MaxQuests` | 3 | 0–10 | Quêtes en cours au plus pour un bot |
| `ArchBot.BotParties` | 1 | 0, 1 | Des bots autonomes proches et de niveaux voisins forment des groupes : le chef chasse, les autres le suivent et l'aident |
| `ArchBot.BotPartySize` | 3 | 2 à 5 | Membres d'un groupe de bots au plus |
| `ArchBot.BotPartyMinutes` | 30 | 5 à 240 | Durée d'un groupe de bots ; un bot sorti d'un groupe reste seul aussi longtemps |
| `ArchBot.BuyGear` | 1 | 0, 1 | Un bot autonome achète chez les marchands d'armes et d'armures les pièces qui valent nettement mieux que les siennes (10 % de gain au moins), d'après leurs caractéristiques et options (quatre au plus par passage, la moitié de sa bourse au plus, 80 % pour un emplacement encore vide, un passage par quart d'heure) |
| `ArchBot.TravelScrolls` | 1 | 0, 1 | Pour une course à plus de 15 000 unités dont le village est au moins trois fois plus près, un bot autonome lit un parchemin tombé des monstres : un aller-retour (« Roundtrip Passport ») s'il chasse là, puis revient à son terrain par son retour ; sinon un retour au village (« Passport ») |
| `ArchBot.CompanionErrands` | 1 | 0, 1 | Un compagnon qui suit son maître va chez le marchand (potions, munitions, vente du butin) ou chez le réparateur, aux mêmes seuils qu'un bot autonome, quand la boutique est à 3000 unités de son maître au plus (en ville), puis revient le suivre ; course abandonnée si le maître s'en va. |
| `ArchBot.CompanionBuyGear` | 1 | 0, 1 | Pendant ces courses, un compagnon achète aussi, avec son propre or, les pièces nettement meilleures que les siennes et les porte (mêmes limites que `BuyGear`, qui ne règle que les bots autonomes) ; sans effet si `CompanionErrands` vaut 0 |
| `ArchBot.Repairs` | 1 | 0, 1 | Un bot autonome à l'équipement porté usé va le faire réparer (forgeron, éleveur) |
| `ArchBot.RepairBelowPercent` | 20 | 1–90 | Durabilité restante (pour cent) d'un objet porté sous laquelle il y va (le client avertit sous 21 %) |
| `ArchBot.HealAllies` | 1 | 0, 1 | Soigner les membres de son groupe et le maître d'un compagnon (et leur donner ses renforcements avec `Buffs`) |
| `ArchBot.Buffs` | 1 | 0, 1 | Entretenir ses renforcements (compétences amies à effet durable), relancés à leur fin |
| `ArchBot.TargetLevelBelow` / `Above` | 6 / 2 | 0–120 | Fenêtre de niveau des cibles choisies |
| `ArchBot.MaxPack` | 5 | 0–50 | Monstres affrontés à la fois au plus (la cible et ceux qui attaqueraient d'eux-mêmes) ; deux de plus par membre du groupe ; 0 : sans limite |
| `ArchBot.LearnFromDeaths` | 1 | 0/1 | Un bot mort évite l'endroit (15 min, doublées à chaque mort au même endroit, 2 h au plus), vise plus faible et moins nombreux (un cran par mort, 4 au plus ; 40 victoires ou un niveau en enlèvent un) et fuit un combat qu'il perd ; trois fuites au même endroit en 20 min sans y gagner valent une mort |
| `ArchBot.FleeHpPercent` | 20 | 0–100 | Fuite sous ce % de PV (sans potion, en surnombre ou face à plus fort) ; 0 : jamais |
| `ArchBot.RestHpPercent` / `RestUntilPercent` | 45 / 85 | 0–100 | Repos hors combat entre ces deux seuils |
| `ArchBot.PotionHpPercent` / `PotionMpPercent` | 50 / 20 | 0–100 | Potion de vie / de mana sous ces seuils (potions de l'inventaire seulement) |
| `ArchBot.EngageHpPercent` | 60 | 0–100 | Un bot autonome n'engage qu'au-dessus de ce % de PV |
| `ArchBot.ResurrectDelaySeconds` | 8 | 0–3600 | Attente avant la résurrection au village |
| `ArchBot.FarFromPlayersUnits` | 30000 | 0–10⁷ | Distance au plus proche vrai joueur au-delà de laquelle un bot est « loin » |
| `ArchBot.FarTickDivisor` | 4 | 1–100 | Un bot loin ne pense qu'un tour sur n, sauf blessé en combat (sous 80 % de PV) |
| `ArchBot.CommandLevel` | 2 | 0–9 | Niveau MJ de `/bot stats`, `spawn`, `despawn`, `population` (0 : désactivées) |
| `ArchBot.AccountPrefix` | `archbot_` | texte | Préfixe des comptes des bots |
| `ArchBot.NamePrefix` | vide | texte | Préfixe des noms des personnages |
| `ArchBot.RotationMinutes` | 0 | 0–100000 | Durée de session d'un bot autonome (±50 %) avant qu'un autre prenne sa place ; 0 : jamais |
| `ArchBot.PopulationByHour` | vide | 24 × 0–300 | Population selon l'heure locale du serveur : 24 pourcentages (0 h à 23 h) de la population de référence (`InitialPopulation`, ou `/bot population n`), la cible glissant d'une heure à la suivante ; vide : population constante |
| `ArchBot.FollowDistance` | 300 | 100–3000 | Distance de suivi par défaut d'un compagnon |
| `ArchBot.Chatter` | 1 | 0/1 | Les bots répondent aux ordres et aux chuchotements |
| `ArchBot.Claude.Enable` | 0 | 0/1 | Un chuchotement qui n'est pas une commande reçoit une réponse de l'API Claude (requête payante) ; sinon l'aide |
| `ArchBot.Claude.ApiKey` | vide | texte | Clé d'API ; vide : `ANTHROPIC_API_KEY`, puis `ANTHROPIC_AUTH_TOKEN` (jeton). Jamais écrite au journal ; ne pas publier un fichier qui la contient |
| `ArchBot.Claude.Model` | `claude-opus-5-5` | texte | Modèle (`claude-sonnet-5-5`, `claude-haiku-5-5`… pour moins cher) |
| `ArchBot.Claude.Effort` | `low` | low…max, vide | Effort du modèle (vide : le sien) |
| `ArchBot.Claude.MaxTokens` | 2048 | 256–16000 | Jetons de sortie par réponse, réflexion comprise |
| `ArchBot.Claude.MaxPerHour` | 120 | 0–100000 | Requêtes par heure glissante, tous bots confondus (0 : sans limite) ; au-delà, l'aide |
| `ArchBot.Claude.History` | 10 | 1–50 | Messages gardés par conversation (bot, joueur), oubliée après 15 min de silence |
| `ArchBot.Claude.BaseUrl` | `https://api.anthropic.com` | URL | Adresse de l'API (mandataire, essai local) |
| `ArchBot.Debug` | 0 | 0/1 | Chaque action dans le journal (`ARCHCORE_TRACE=1` pour le niveau DEBUG), rapport de métriques tous les 20 tours |

## Exemples

Serveur peu peuplé, bots discrets :

```text
ArchBot.InitialPopulation = 10
ArchBot.MaxBots = 30
ArchBot.MinLevel = 1
ArchBot.MaxLevel = 15
ArchBot.RotationMinutes = 90
```

Monde calme la nuit, animé en soirée (20 bots de référence : 2 à 4 h du matin, 24 vers 20 h) :

```text
ArchBot.InitialPopulation = 20
ArchBot.PopulationByHour = "30, 20, 15, 10, 10, 15, 25, 40, 50, 60, 65, 70, 75, 70, 70, 75, 80, 90, 100, 110, 120, 110, 80, 50"
```

Compagnons seulement :

```text
ArchBot.AutonomousBots = 0
ArchBot.CompanionBots = 1
ArchBot.MaxBots = 20
```

Serveur de test chargé (tous les bots pensent à chaque tour, traces) :

```text
ArchBot.InitialPopulation = 100
ArchBot.MaxBots = 150
ArchBot.SpawnIntervalMs = 500
ArchBot.FarTickDivisor = 1
ArchBot.Debug = 1
```
