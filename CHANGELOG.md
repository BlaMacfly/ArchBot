# Journal des versions

## Non publié — 2026-12-17 (bots DragonScion)

- **Vraie distance de marche** : la recherche élargie mesurait les terrains à vol d'oiseau. Un bot arrivait dans une ville
  dont le terrain « à 170 000 unités » en demandait plus de 900 000 à pied, y renonçait, puis repartait dans une autre. Elle
  compte maintenant la marche, obstacles contournés, et va jusqu'à cinq fois `ArchBot.MaxTravelUnits`. Les distances sont
  calculées dans un fil à part : le serveur ne les attend pas.
- **Créatures de siège** : les catapultes et camps de siège, absents hors des sièges, ne comptent plus comme terrain de
  chasse ni comme danger. Un DragonScion tournait depuis cinq heures entre cinq de ces terrains, sans un monstre.
- **Terrain vide** : un terrain où aucune proie ne se montre est écarté dix minutes ; avant, deux terrains vides se
  renvoyaient le bot sans fin.
- **Longs trajets** : 150 000 cases explorées au plus au lieu de 60 000 ; des bots de niveau 1 et 2 renonçaient à un trajet
  qui existait.
- Ces bots vont maintenant au bon endroit, mais restent faibles, faute d'équipement : voir docs/TESTS.md.
- Tests : 123 tests ArchBot (`terrains_vides_ecartes`), 424 tests ArchCore (`marche_reelle`).

## Non publié — 2026-12-17 (options à déclenchement)

- **Valeur de l'équipement** : les options à déclenchement comptent, à leur effet moyen en combat. Coup critique et
  blessure : dégâts par seconde ajoutés. Étourdissement et coup reçu changé en PV : un point par pour cent de coups évités,
  comme l'esquive. Régénération : au prix des PV et des PM. Avant, un bot vendait une pièce dont tout l'intérêt était là.
- **Vitesse d'attaque** d'une pièce autre que l'arme (gants…) : pesée sur les dégâts d'une arme ordinaire du niveau du bot,
  et non plus sur ses dégâts à mains nues, qui la rendaient presque sans valeur.
- Tests : 122 tests ArchBot (`options_a_declenchement`).

## Non publié — 2026-12-17 (mesure de charge)

- **`/bot stats` dit où passe le temps** : une ligne « Étapes » donne, pour les huit étapes les plus longues du tour d'IA
  (recherche de terrains, perception, pensée, marchand, chaque sorte d'action…), la durée moyenne, la plus longue et le
  nombre.
- **Ventes étalées** : un bot vend cinq objets par tour d'IA au lieu de vider son sac d'un coup. Chaque vente est une
  écriture en base, et un sac plein (plus de cent objets parfois) faisait attendre tous les joueurs plusieurs dixièmes de
  seconde. Attaqué, il arrête de vendre.
- Essai jusqu'à 200 bots : 31 ms par tour en moyenne, 83 ms au plus (un tour toutes les 500 ms).

## Non publié — 2026-12-17 (fuites répétées)

- **Un bot retient ses fuites** (`ArchBot.LearnFromDeaths`) : trois fuites au même endroit en vingt minutes, sans cinq
  victoires de suite entre-temps, valent une mort. Il évite l'endroit, choisit un autre terrain et baisse d'un cran le
  niveau de ses proies. Avant, un bot qui fuyait sans mourir retournait sans fin au même terrain trop dur. Une fuite en
  route, pendant une course ou faute de munitions ne compte pas.
- Tests : 121 tests ArchBot (`fuites_repetees_comme_une_mort`, `fuites_repetees_terrain_quitte`).

## Non publié — 2026-12-16 (bots sans terrain de chasse)

- **Recherche élargie** : un bot à qui aucun terrain de son niveau ne convenait errait sans combattre. Il cherche
  maintenant jusqu'à quatre fois `ArchBot.MaxTravelUnits`, un premier portail à 60 000 unités au plus et six portails à
  la suite, en passant au besoin par une zone de combat entre joueurs. Les DragonScion de bas niveau quittent ainsi leur
  continent, où rien n'est à chasser pour eux, par des portails gratuits.
- **Longs trajets** : au-delà de 8000 unités, le chemin entier est calculé au départ et contourne le relief ; avant, le
  bot allait au plus droit et s'arrêtait contre une montagne. Il fait aussi un détour pour ne pas traverser les endroits
  où se promènent des monstres agressifs trop forts pour le bot, quand un autre chemin existe.
- **Terrain sans chemin** : un terrain à plus de 24 000 unités, vers lequel aucun chemin n'est trouvé, est écarté tout de
  suite avec ses voisins ; avant, le bot partait tout droit et s'arrêtait en route.
- **Groupes de bots** : un groupe dont le chef n'a aucun terrain à pied se sépare (son chef ne prend pas de portail).
- Un itinéraire par portail que le bot ne peut pas payer n'est plus proposé.
- Tests : 119 tests ArchBot (`long_trajet_autour_d_un_grand_obstacle`, `long_trajet_contourne_les_monstres_trop_forts`,
  `long_voyage_autour_du_relief`, `terrain_lointain_sans_chemin_ecarte`).

## Non publié — 2026-12-16 (prudence et bots enfermés)

- **Un bot retient ses morts** (`ArchBot.LearnFromDeaths`, 1 par défaut) : il évite l'endroit (15 minutes, puis le
  double à chaque mort au même endroit, 2 heures au plus), oublie un terrain de chasse ou un voyage qui y mène, et
  chasse des monstres plus faibles et moins nombreux, un cran par mort (4 au plus) ; 40 victoires de suite ou un niveau
  enlèvent un cran. Un chef de groupe de bots apprend aussi des morts de ses membres. Avant, un bot ressuscité
  repartait droit vers l'endroit de sa mort.
- **`ArchBot.MaxPack`** (5 par défaut, 0 : sans limite) : un bot autonome laisse un monstre entouré de trop de monstres
  qui attaquent d'eux-mêmes, et préfère les proies isolées ; deux de plus par membre du groupe.
- **Fuite plus tôt** : un bot qui perd son combat au rythme mesuré fuit sans attendre `FleeHpPercent` ; remis d'aplomb
  par ses potions, il refait face. Blessé en combat, il pense à chaque tour même loin des vrais joueurs (il pouvait
  attendre 2 s avant de boire ou de fuir).
- **Correctif, bots enfermés** : un bot arrêté sur du sol bloqué ou dans une poche fermée y restait immobile pour
  toujours. Il rejoint maintenant le sol libre le plus proche et repart. Une fuite ne traverse plus un obstacle s'il
  existe un autre trajet.
- Douze terrains de chasse proposés à un bot au lieu de trois, pour qu'il en reste hors des endroits évités.
- `ArchBot.Debug` : état détaillé de chaque bot dans le journal, chaque minute.
- Tests : 115 tests ArchBot (`mort_retenue_terrain_evite`, `meute_trop_nombreuse_laissee`, `bot_enferme_sort_et_repart`,
  `fuite_sans_traverser_un_obstacle`…).

## Non publié — 2026-12-16 (remise à zéro des bots)

- **`ArchBot.ResetLevel`** (0 par défaut : jamais) : un bot autonome qui atteint ce niveau quitte le monde au calme, son
  personnage est supprimé et un autre prend sa place (un de la réserve sous ce niveau, sinon un nouveau de `MinLevel` à
  `MaxLevel`). La population garde ainsi des bots de bas niveau avec le temps. Un par minute au plus ; ni les
  compagnons engagés ni les bots groupés avec un joueur.
- **`/bot reset <nom>`** et **`/bot reset all confirm`** (MJ) : la même chose à la main, pour un bot ou pour tous.
  `/bot stats` compte les remises à zéro.
- Un personnage de bot supprimé libère son nom (« nom#id »), comme une suppression par le joueur
  (`PersistCharacters = 0` compris).
- Tests : 106 tests ArchBot (`niveau_de_remise_a_zero`) ; nouveau scénario `sim bots … reset`.

## Non publié — 2026-12-16 (achat d'équipement des compagnons)

- **Achat d'équipement des compagnons** (`ArchBot.CompanionBuyGear`, 1 par défaut) : quand son maître est près d'un
  marchand d'armes ou d'armures (3000 unités), un compagnon y achète avec son propre or les pièces nettement meilleures
  que les siennes et les porte aussitôt : deux par passage, la moitié de sa bourse au plus, un passage par quart
  d'heure, après la réparation et les potions. Les suiveurs d'un groupe de bots en profitent aussi. `BuyGear` ne règle
  que les bots autonomes.
- **Achats utiles seulement** : une pièce n'est achetée (bots autonomes compris) que si elle vaut au moins 10 % de plus
  que ce qu'elle ôterait (`gear::worth_buying`) ; une pièce trouvée est toujours portée au moindre gain.
- Tests : 105 tests ArchBot (`achat_seulement_si_nettement_mieux`, achats ajoutés à
  `compagnon_fait_ses_courses_pres_de_son_maitre`) ; `sim bots … companion` passe le joueur chez le marchand d'armes.

## Non publié — 2026-12-15 (options et sertissages)

- **Valeur de l'exemplaire** : un bot compte ce qu'une pièce apporte vraiment, pas seulement son modèle : options
  tirées, renforcement, pierres d'esprit, options des runes et options liées, appliqués par les fonctions d'ArchCore
  (`convert::effective`, `with_equipment`, `OptionCatalog::apply`) au personnage sans équipement. Entre deux armes du
  même modèle, il porte et garde celle aux meilleures options. Les pièces d'une boutique comptent leurs options fixes.
- Nouveaux termes : PM, résistance physique, blocage des compétences, esquive des options, vitesse d'attaque d'une
  pièce autre que l'arme. Les PV valent un dixième de point (un cinquième avant), d'après les paliers de la table
  d'options d'origine (1 à 24 points de dégâts, 10 à 240 PV).
- **Correctif** : la constitution et la sagesse comptent de nouveau. Le journal précédent disait qu'elles n'entraient
  dans aucune formule d'ArchCore : c'est faux, `character::derive_points` donne 8 PV par constitution et 5,38 PM par
  sagesse. La dextérité compte aussi pour la précision et l'esquive (`character::ratings`).
- Tests : 104 tests ArchBot (`options_de_l_exemplaire`).

## Non publié — 2026-12-15 (courses des compagnons)

- **Courses des compagnons** (`ArchBot.CompanionErrands`, 1 par défaut) : un compagnon qui suit son maître va chez
  le marchand (potions, munitions, vente du butin) ou chez le réparateur, aux mêmes seuils qu'un bot autonome,
  quand la boutique est à 3000 unités de son maître (en ville) ; il revient ensuite le suivre. Course abandonnée si
  le maître s'éloigne de la boutique, disparaît ou meurt, ou au bout de 3 min. L'hôte ne lui propose que les
  boutiques proches, revues toutes les 15 s. Les suiveurs d'un groupe de bots en profitent quand leur chef passe
  près d'une boutique : un suiveur en course n'est plus renvoyé du groupe (« chef hors de vue », « plus de
  potions », « sac plein »), et il a jusqu'à 6000 unités pour rejoindre son chef.
- **Correctif** : `ArchBot.TravelScrolls` manquait à la liste des clés connues (avertissement « clé inconnue » au
  démarrage alors que la valeur était lue).
- Tests : 103 tests ArchBot (`compagnon_fait_ses_courses_pres_de_son_maitre`) ; `sim bots … companion` passe
  maintenant le joueur en ville et vérifie la course du compagnon chez le marchand.

## Non publié — 2026-12-15 (caractéristiques selon la classe)

- **Valeur de l'équipement selon la classe** : les caractéristiques en plus d'une pièce (anneaux, colliers…) ne valent
  plus trois points chacune quelle que soit la classe ; elles valent les dégâts moyens qu'un point ajoute à chaque
  coup dans la formule d'ArchCore (`combat::Attacker::damage_range`) : force 0,342 au corps à corps, dextérité 0,228
  et force 0,114 au tir, intelligence 0,41 en magie. La constitution et la sagesse n'entrent dans aucune formule
  d'ArchCore : elles ne comptent pas (le niveau d'objet départage). Un mage préfère donc un anneau d'intelligence, un
  guerrier un anneau de force (`gear::stat_weights`, `ItemStats::stat_bonus` par caractéristique et `wearer`).
- Tests : 102 tests ArchBot (`caracteristiques_selon_la_classe`).

## Non publié — 2026-12-14 (pont vers l'API Claude)

- **Réponses en langage naturel** (`ArchBot.Claude.*`, désactivé par défaut) : un chuchotement qui n'est pas une
  commande part vers l'API Claude (`POST /v1/messages`, en HTTP direct : Rust n'a pas de SDK officiel) ; le bot
  répond dans la langue du joueur, en une ou deux phrases, selon ce qu'il est (nom, race, classe, niveau), ce qu'il
  fait et son maître. Modèle `claude-opus-5-5` par défaut, effort `low`, repli côté serveur après un refus
  (`fallbacks: "default"`), deux nouvelles tentatives sur 429/5xx.
- Clé : `ArchBot.Claude.ApiKey`, sinon `ANTHROPIC_API_KEY`, sinon `ANTHROPIC_AUTH_TOKEN` ; jamais écrite au journal.
- Conversation courte par (bot, joueur) (`ArchBot.Claude.History` messages, oubliée après 15 min) ; un message
  reçu pendant une requête attend la réponse puis part ; `ArchBot.Claude.MaxPerHour` requêtes par heure (120).
  Échec ou limite atteinte : le bot répond comme avant (aide des commandes).
- L'appel HTTPS, bloquant, tourne dans une tâche à part (`archcore/claude.rs`) ; la réponse est chuchotée au tour
  suivant du gestionnaire. `/bot stats` : requêtes, réponses, échecs.
- Moteur : module `archbot::claude` (prompt, requête, lecture de la réponse, ligne de discussion, mémoire, limite) ;
  fonctionnalité `claude-http` (par défaut) pour le transport (`ureq`, TLS rustls).
- `sim bots` : un message libre et deux messages enchaînés (18 points).
- Tests : 101 tests ArchBot (8 nouveaux sur le pont, 1 sur la configuration).

## Non publié — 2026-12-14 (parchemins de voyage)

- **Parchemins de voyage** (`ArchBot.TravelScrolls`, activé par défaut) : pour une course à plus de 15 000 unités
  (marchand, réparateur, équipement, quête) dont le village est au moins trois fois plus près, un bot autonome lit,
  hors combat, un « Roundtrip Passport » s'il chasse là, sinon un « Passport ». La course finie, il revient à son
  terrain de chasse par le retour de l'aller-retour. Les parchemins tombent des monstres ; le bot les gardait déjà.
  Lecture par AGPMITEM op 3 et retour par l'op 6, comme le client (`archcore/scrolls.rs`) ; refusé (combat, région),
  plus de parchemin pendant dix minutes.
- Statut du bot : « N trajet(s) en portail et M par parchemin ».
- Tests : 92 tests ArchBot (scénario `parchemin_aller_retour_pour_une_course_lointaine`).

## Non publié — 2026-12-14 (recettes au-delà du niveau 1)

- **Entraînement de production** : une quête qui demande une recette au-dessus de la compétence du bot (jusqu'au
  niveau 5) n'est plus écartée. Le bot fabrique d'abord des recettes de son niveau (`QuestBoard::craft_now` et
  `training` : celle à laquelle il manque le moins de matériaux à récolter, puis déjà apprise, puis la moins chère),
  avec le même parcours que pour la recette de la quête (apprentissage, recette achetée, récolte, fabrication), puis
  achète la recette visée quand la compétence l'atteint. Journal : « … s'entraîne : Deer Potion (compétence au niveau
  2, 185 d'expérience ; recette visée au niveau 3) ».
- **Abandon des quêtes** : `QuestView::progress` (expérience de la compétence de fabrication et de la récolte) ;
  tant qu'elle change, une quête n'est pas abandonnée au bout de 45 minutes.
- Les quêtes dont la recette dépasse le niveau 5 ne sont plus comptées à la portée des bots (3 019 au lieu de 3 026).
- Simulateur : un monstre réapparu peut de nouveau être récolté.
- Tests : 91 tests ArchBot (scénario `entrainement_avant_la_recette`, qui échoue sans l'avancée).

## Non publié — 2026-12-14 (portails enchaînés)

- **Itinéraires à plusieurs portails** : un bot autonome peut prendre jusqu'à trois portails à la suite vers un
  terrain de chasse. L'adaptateur relie les trajets dont le portail suivant est à 8000 unités au plus de l'arrivée
  précédente et cherche, couche par couche, les itinéraires les moins longs à pied (2000 unités comptées par trajet de
  plus). `PortalRoute` porte les trajets suivants (`then`, `PortalHop`), son prix total, et `next_leg` donne la suite
  à chaque arrivée.
- Un itinéraire n'est pris que si le bot peut payer tous ses trajets avec 30 % de marge pour la taxe des régions.
- Journal : « part chasser … par 3 portails », et chaque trajet réussi (« prend le portail « … » → « … » ») ; le
  statut d'un bot donne le nombre de portails restants. Au recensement : nombre d'enchaînements possibles.
- Tests : 90 tests ArchBot (`itineraire_a_plusieurs_portails`, scénario `portails_enchaines`).

## Non publié — 2026-12-14 (équipement selon les caractéristiques)

- **Valeur de l'équipement** (`archbot::gear`) : un bot porte, achète ou garde une pièce si elle vaut plus que tout ce
  qu'elle ôterait (l'arme et le bouclier pour une arme à deux mains), et non plus si son niveau d'objet est plus haut.
  La valeur additionne les dégâts moyens par seconde d'une arme (physiques, élémentaires, héroïques ; la vitesse
  d'attaque compte les coups par minute, comme le combat d'ArchCore), les défenses physique et héroïque, la moitié des
  défenses élémentaires, l'esquive, le blocage, un cinquième des PV et de la précision et trois points par
  caractéristique en plus. À valeur égale (bijoux sans caractéristique de base), le niveau d'objet départage ; aucune
  pièce ne peut en remplacer une autre puis être remplacée par elle.
- La même règle sert à `EquipUpgrades`, aux achats chez les marchands d'équipement (classés par gain de valeur) et au
  tri du butin à vendre. Journal : « Huzym s'équipe (partie 10, niveau d'objet 14, valeur +11.4) ».
- Non comptés : options tirées à la création, sockets, renforcement, intérêt d'une caractéristique pour la classe.
- Vérifié : ArchBot 88 tests (2 de plus), ArchCore patché 422 tests, `sim bots` 16/16 ; essai réel (20 bots, 10 min,
  cinq bots de niveau 15 avec 20 000 pièces) : 42 changements d'équipement, 2 au plus sur une même partie d'un bot,
  chacun un gain ; 17 pièces d'équipement achetées (Hammer Staff, Bone Staff, Slaymore, High Wizard Robe, Light Crossbow…) ; 182 victoires, 0 erreur.

## Non publié — 2026-12-14 (arrêt par compte à rebours)

- Vérifié : `server shutdown` et `/announce_restart` (`World.ExitOnRestart = 1`) passent désormais par le même arrêt
  propre que Ctrl+C dans ArchCore (`world::shutdown::request`), donc par `archbot::shutdown` : 20 bots sortis du monde
  (positions et progression enregistrées) avant les joueurs, puis bases fermées, 0 erreur (`archcore sim shutdown`).
  La limite « arrêt propre seulement par Ctrl+C » est retirée de `LIMITATIONS.md` ; aucun code changé.

## Non publié — 2026-12-14 (population selon l'heure)

- **Population jour/nuit** : nouvelle clé `ArchBot.PopulationByHour`, 24 pourcentages (de 0 h à 23 h, heure locale du
  serveur, 0 à 300) de la population de référence (`InitialPopulation`, ou `/bot population n`). La population visée
  glisse d'une heure à la suivante (pas de palier brutal) ; les bots en trop se déconnectent au calme, comme des
  joueurs, et les manquants entrent au rythme de `SpawnIntervalMs`. Chaque changement est écrit au journal
  (« horaire 02h04 (93 % de 20) : population visée 19 → 18 »). Vide (défaut) : population constante, comme avant.
- `/bot population n` fixe la référence et indique la part prévue pour l'heure ; `/bot spawn` et `/bot despawn`
  recalculent la référence pour que leur effet tienne à cette heure. Arrêt du serveur : référence remise à 0.
- Vérifié : ArchBot 86 tests (horaire du moteur, lecture de la clé), ArchCore patché 422 tests, `sim bots` 16/16 ;
  essai réel (20 bots, horaire de 100 % à 02 h vers 0 % à 03 h) : population visée 20 → 19 → 18 → 17 → 16 à 02h01,
  02h04, 02h07 et 02h10, un bot déconnecté au calme à chaque pas (Cybrudrun, Kretyth, Hymloshoul, Shithia), 288
  victoires pendant l'essai, 0 erreur.

## Non publié — 2026-12-13 (objets cuisinés ou distillés)

- **Objets de quête fabriqués** : l'objet à rapporter qui ne s'achète pas et ne se récolte pas, mais se cuisine
  (Cooking) ou se distille (Alchemy) avec une recette sans titre dont chaque matériau se récolte ou se vend en or,
  rend la quête faisable : 28 quêtes de plus, 3 026 à la portée des bots. Le bot achète les matériaux vendus, apprend
  Collection Skill si un matériau se récolte, puis la compétence de la fabrication et sa recette chez le PNJ « Cook »
  ou « Alchemist » (AGPMEVENTPRODUCT op 0, 2 et 4), achète l'outil (Cooking Tools, Alchemy Cauldron), récolte les
  matériaux sur les cadavres et fabrique l'objet comme la fenêtre du client (AGPMPRODUCT op 0). Recette, niveau,
  outil, matériaux et réussite (70 %, matériaux perdus en cas d'échec) restent ceux d'ArchCore ; le bot recommence
  tant qu'il manque l'objet. Seules les recettes de niveau 1 sont visées (la compétence n'a pas encore monté).
- Matériaux de la recette et outils de production gardés (jamais revendus). Fabrications comptées dans le statut du
  bot et dans `/bot stats` (`quest_craft`).
- **Corrigé** : un achat pour une quête (ici un matériau) mettait la quête de côté dix minutes et bloquait aussi sa
  préparation ; la préparation ne dépend plus que de son propre lieu.
- **Corrigé** : avec plusieurs quêtes remplies, le bot rendait toujours la première du journal, même si son PNJ était
  injoignable, et la retentait sans fin ; il rend désormais la plus proche, et une course de quête abandonnée (lieu
  injoignable, trop longue) met sa quête de côté dix minutes.
- Vérifié : ArchBot 84 tests (2 scénarios de plus, le premier renforcé), ArchCore patché 422 tests, `sim bots` 16/16 ;
  essai dirigé : Ozir, Kretyth et Huzym (humains, niveau 11) préparés chez Iva et Leona, Soup of Attack cuisinée et
  « Show What You've Got » rendue par Ozir ; Peban et Zeidrirn (niveau 15) préparés chez Iva et Jeriad, Deer Potion
  distillée et « Making Potion » rendue par Peban, Zeidrirn récoltant lui-même ses matériaux (deux échecs à 70 %) ;
  0 erreur.

## Non publié — 2026-12-13 (récolte sur les cadavres)

- **Objets de quête récoltés** : l'objet à rapporter qui ne vient pas de la quête et ne se vend pas en or, mais se
  récolte sur les cadavres d'un monstre présent (cuir, corne, dent, viande, organe…), rend la quête faisable : 341
  quêtes de plus, 2 998 à la portée des bots. Le bot apprend d'abord Collection Skill chez un PNJ « Adventurer »
  (fenêtre puis apprentissage, AGPMEVENTPRODUCT op 0 et 2), achète le Gathering Knife chez un marchand, chasse les
  monstres qui donnent l'objet au niveau de sa compétence, puis récolte leurs cadavres comme le client : lancement de
  la compétence, barre de 5,4 s sur place, AGPMPRODUCT op 2. Réussite, objet tiré, réservation du cadavre, portée et
  outil restent ceux d'ArchCore.
- La récolte passe avant un nouveau combat quand aucun monstre n'attaque (le cadavre disparaît au bout de 20 s).
- Récoltes et préparations comptées dans le statut du bot et dans `/bot stats` (`harvest_end`, `harvest_prep`).
- Vérifié : ArchBot 82 tests (1 scénario de plus), ArchCore patché 422 tests, `sim bots` 16/16 ; essai dirigé (trois
  humains au niveau 8) : Collection Skill apprise chez Kauman, couteau acheté, 6 récoltes et 1 échec, « Test of
  Suspicion » rendue par Huzym et Ozir, 0 erreur.

## Non publié — 2026-12-13 (quêtes des objets du monde)

- **Objets du monde donneurs de quêtes** : les objets qui portent l'événement de quête (table `quest_object`, lue au
  premier tour : 51 donnent ou reprennent des quêtes, de niveau 28 à 75) servent de donneurs comme les PNJ. Le bot
  s'en approche et rejoue les paquets du client (EVENT_BASE { type 1, numéro de l'objet, -, 27 }, portée 1600) ; une
  quête qu'un objet reprend peut désormais être prise. 2 657 quêtes à la portée des bots.

## Non publié — 2026-12-13 (rôles en combat)

- **Rôles actifs dans les groupes de bots** : un chef tank s'en prend d'abord au monstre qui attaque un membre du groupe,
  même hors de sa fenêtre de niveau ; derrière un tank, les membres « dégâts » attendent que le chef ait engagé sa
  cible avant de la frapper ; le premier membre qui sait soigner un allié devient le soigneur du groupe (un peu en
  retrait, soigne dès 80 % de PV au lieu de 60, ne choisit pas de cible lui-même, garde la moitié de son mana pour les
  soins). Le rôle s'affiche dans le statut du bot et dans le journal (« Ozir (niveau 7, tank) mène Peban (dégâts) »).
- Pas de provocation : aucun personnage ne possède Provoke dans les données ; le tank protège en attaquant.

## Non publié — 2026-12-13 (groupes de bots)

- **Groupes de bots** : toutes les 30 s, des bots autonomes libres, proches (5 000 unités) et de niveaux voisins (3
  niveaux d'écart au plus) forment un groupe d'ArchCore de `BotPartySize` membres, des rôles variés d'abord (tank,
  dégâts, soutien), un tank pour chef s'il y en a un. Le chef reste autonome (sans portail) ; les autres le suivent en
  compagnons défensifs, frappent sa cible et soignent le groupe. Un membre part s'il n'a plus de potions ou de place,
  ou s'il perd le chef de vue ; le groupe dure `BotPartyMinutes`, puis chacun reste seul aussi longtemps. Nouvelles
  clés `ArchBot.BotParties` (1), `ArchBot.BotPartySize` (3), `ArchBot.BotPartyMinutes` (30) ; groupes formés et
  dissous comptés dans `/bot stats`.
- Les membres d'un groupe de bots comptent dans la population visée (seul le compagnon d'un joueur en sort).
- Vérifié : ArchBot 79 tests (1 test de formation de plus), ArchCore patché 422 tests, `sim bots` 16/16 ; 20 bots,
  deux fois 10 min : 6 groupes formés, chefs et membres au combat ensemble, groupes dissous à l'heure, population
  stable, 0 erreur. Patch d'ArchCore inchangé.

EN — Bot parties: every 30 seconds, free autonomous bots that are close (5,000 units) and of close levels (3 levels
apart at most) form an ArchCore party of `BotPartySize` members, varied roles first, a tank leading when there is
one. The leader stays autonomous (no portals); the others follow it as defensive companions, hit its target and heal
the party. New keys `ArchBot.BotParties`, `ArchBot.BotPartySize`, `ArchBot.BotPartyMinutes`. 79 engine tests, 422
patched ArchCore tests, `sim bots` 16/16; live run: 6 parties formed, members fighting with their leader, no error.

## Non publié — 2026-12-13 (achat d'équipement)

- **Achat d'équipement** : un bot autonome va chez le marchand d'armes ou d'armures le plus proche qui vend en or une
  pièce d'un niveau d'objet supérieur à la sienne (qu'il peut porter, comparée à tout ce qu'elle ôterait), l'achète
  et la porte aussitôt ; deux pièces au plus par passage, le plus grand progrès d'abord, la moitié de sa bourse au
  plus, un passage tous les quarts d'heure. Nouvelle clé `ArchBot.BuyGear` (1 par défaut). Passages comptés dans le
  statut d'un bot et parmi les actions de `/bot stats` (`gear_buy`).
- Vérifié : ArchBot 78 tests (1 scénario de plus), ArchCore patché 422 tests, `sim bots` 16/16 ; 20 bots pendant 9
  min : 74 marchands d'équipement, 9 passages, 15 pièces achetées et portées, aucun changement de pièce en boucle, 0
  erreur. Patch d'ArchCore inchangé.

EN — Gear purchases: autonomous bots buy better weapons and armour (higher item level than what they would replace,
wearable by them) from the nearest merchant, at most two pieces per visit, half their money at most, one visit every
quarter of an hour, and wear them at once. New key `ArchBot.BuyGear` (default 1). 78 engine tests, 422 patched
ArchCore tests, `sim bots` 16/16; live run: 9 visits, 15 pieces bought and worn, no error.

## Non publié — 2026-12-13 (objets de quête achetés)

- **Achat d'objets de quête** : quand une quête demande de rapporter un objet vendu en or chez un marchand (potion,
  arme, nourriture), le bot fait le reste de la quête, va l'acheter chez le marchand le plus proche, puis rend la quête.
  Il ne prend une telle quête que s'il peut la payer (prix avec 30 % de marge pour la taxe) ; l'objet acheté n'est
  jamais revendu. 2 633 quêtes à sa portée au lieu de 2 462 (environ 1 750 en tenant compte des suites, au lieu de
  1 380).
- **Correctif** : un archer qui portait un arc et une arbalète du même niveau changeait d'arme toutes les 30 s (chaque
  arme à deux mains laissait l'autre main vide, prise pour une place libre). Un objet n'est plus porté que s'il dépasse
  tout ce qu'il ôterait, et un objet ainsi écarté peut être vendu.
- Vérifié : ArchBot 77 tests (1 scénario de plus), ArchCore patché 422 tests, `sim bots` 16/16 ; 20 bots pendant 15
  min : 66 quêtes prises, 46 rendues, 3 achats pour une quête, 0 erreur ; 7 min de plus après le correctif, sans
  changement d'arme en boucle. Patch d'ArchCore inchangé.

EN — Quest items bought: when a quest asks for an item a merchant sells for gold, the bot buys it at the nearest
merchant before returning the quest, and only takes such a quest when it can afford it. 2,633 quests within reach
instead of 2,462. Fix: an archer holding a bow and a crossbow of the same level no longer swaps weapons every 30
seconds. 77 engine tests, 422 patched ArchCore tests, `sim bots` 16/16, live run: 66 quests taken, 46 returned, 3
quest purchases, no error.

## Non publié — 2026-12-13 (quêtes de ramassage)

- **Ramassage sur les objets du monde** : un bot prend aussi les quêtes qui demandent de ramasser un objet sur un objet
  du monde ; il y va (après le marchand, avant une nouvelle quête), reste 5 s sur place comme la barre du client, prend
  un exemplaire par passage, puis rend la quête. Douze ramassages sans résultat en dix minutes : l'objet est laissé de
  côté dix minutes. 2 462 quêtes à sa portée au lieu de 1 882 (environ 1 380 en tenant compte des suites, au lieu de
  670).
- Adaptateur : objets du monde à quêtes recensés (609, un point où les aborder), op 11 rejouée sur le plus proche à
  portée ; une quête n'est proposée que si un PNJ la reprend à `MaxTravelUnits` au plus. Ramassages comptés dans le
  statut d'un bot et parmi les actions de `/bot stats`.
- Vérifié : ArchBot 76 tests (2 scénarios de plus), ArchCore patché 422 tests, `sim bots` 16/16 ; 20 bots pendant 15
  min : 58 quêtes prises, 46 rendues, 4 ramassages, aucun refus, 0 erreur. Patch d'ArchCore inchangé.

EN — Gathering quests: bots also take quests that ask for an item gathered on a world object; they walk there, stay
5 seconds like the client's bar, take one item per visit, then return the quest. 2,462 quests within reach instead of
1,882. 76 engine tests, 422 patched ArchCore tests, `sim bots` 16/16, live run with 20 bots for 15 minutes: 58 quests
taken, 46 returned, 4 gathers, no error.

## Non publié — 2026-12-13 (quêtes de messager)

- **Quêtes de messager** : un bot prend aussi les quêtes sans rien à tuer ni à réunir, sinon l'objet remis au départ,
  et les rend au PNJ qui les reprend (1 882 quêtes à sa portée au lieu de 1 137). Les suites de quêtes avancent donc
  au-delà de leurs étapes de messager (The Human Village, The Lost Anchor, Retrieve the Anchor…).
- Un bot avancé reprend les suites à leur début : les monstres demandés par une quête comptent même sous sa fenêtre de
  niveau (ils restent ignorés sinon), et une quête n'est plus écartée parce que ses monstres sont trop faibles. Sur le
  serveur principal (bots de niveau 9 à 22), aucune quête n'était prise : celles de leur niveau exigent la précédente.
- Correctifs du lot précédent : une quête remplie juste après sa prise n'était rendue qu'au bout de dix minutes (délai
  de la prise appliqué à la remise) ; un bot revenait prendre une quête déjà en cours tant que l'offre de l'hôte
  n'était pas refaite.
- Vérifié : ArchBot 74 tests (2 scénarios de plus, 1 test de ciblage), ArchCore patché 422 tests, `sim bots` 16/16 ;
  20 bots (dont cinq de niveau 15) pendant 12 min : 49 quêtes prises, 38 rendues, aucun refus, 0 erreur. Patch
  d'ArchCore inchangé.

EN — Messenger quests: bots also take quests with nothing to kill or collect but the item given at the start, and
return them to the NPC that takes them back (1,882 quests instead of 1,137), so quest chains go past their messenger
steps. An advanced bot restarts chains from the beginning: monsters a quest asks for count even below its level
window. Fixes: a quest completed right after it was taken was returned only ten minutes later; a bot could go back
for a quest it already had. 74 engine tests, 422 patched ArchCore tests, `sim bots` 16/16, live run with 20 bots
(five of them level 15) for 12 minutes: 49 quests taken, 38 returned, no error.

## Non publié — 2026-12-12 (quêtes)

- **Quêtes de chasse** (`ArchBot.Quests`, `ArchBot.MaxQuests` = 3) : un bot autonome prend chez le PNJ le plus proche
  une quête de son niveau qui ne demande que de la chasse (monstres à tuer, objet qu'ils laissent), chasse de
  préférence les monstres qu'elle demande (et va vers leur point d'apparition le plus proche s'il n'y en a pas
  autour), puis la rend au PNJ qui la reprend contre sa récompense. Une quête qui n'avance pas en 45 min est
  abandonnée ; une prise ou une remise sans effet n'est pas retentée avant dix minutes.
- Adaptateur `archcore/quests.rs` : PNJ de quête et quêtes de chasse recensés (ramassage, objet remis au départ ou à
  trouver ailleurs écartés), passage par les paquets du client (0x3E op 0, puis 0x13 op 0, 2 ou 6) ; niveau, race,
  classe, quête précédente, journal, portée, objectifs et place dans le sac restent contrôlés par le serveur.
- Quêtes prises, rendues et abandonnées comptées dans `/bot stats` et le statut d'un bot.
- Vérifié : ArchBot 71 tests (3 scénarios de plus), ArchCore patché 422 tests (1 de l'adaptateur), `sim bots` 16/16 ;
  20 bots sur le serveur de test pendant 15 min : 21 quêtes prises, 11 rendues, aucun refus, 0 erreur. Patch
  d'ArchCore inchangé.

EN — Hunting quests: an autonomous bot takes, from the nearest NPC, a quest of its level that only asks for hunting
(monsters to kill, items they drop), hunts those monsters first, then returns the quest for its reward; a quest that
does not progress in 45 minutes is abandoned (`ArchBot.Quests`, `ArchBot.MaxQuests` = 3). 71 engine tests, 422
patched ArchCore tests, `sim bots` 16/16, live run with 20 bots for 15 minutes (21 quests taken, 11 returned, no
error).

## Non publié — 2026-12-12 (munitions)

- **Munitions** (`ArchBot.AmmoStock`, 1000) : un bot à l'arc ou à l'arbalète compte ses flèches ou carreaux ; au quart
  du stock visé, il va chez le marchand qui en vend (le plus proche, jusqu'à trois fois `MaxTravelUnits` s'il n'en a
  plus) et en rachète avec ses potions. Sans munition, il n'engage plus de proie et fuit qui l'attaque, vers ce
  marchand : le serveur arrêtait chacune de ses attaques.
- Adaptateur : marchands de munitions recensés (24 sur 29 marchands de potions), achat par les paquets du client.
- Vérifié : ArchBot 68 tests (3 scénarios de plus), ArchCore patché 421 tests, `sim bots` 16/16 ; 20 bots sur le
  serveur de test : les trois archers créés sans flèches en rachètent 1000 et chassent de nouveau, 0 erreur. Patch
  d'ArchCore inchangé. Les flèches sont gratuites dans ArchCore (prix de 0,1 arrondi à 0 à l'import).

EN — Ammunition: a bow or crossbow bot counts its arrows or bolts; at a quarter of `ArchBot.AmmoStock` (1000) it walks
to the nearest merchant that sells them (up to three times `MaxTravelUnits` when it has none left) and buys them with
its potions. Out of ammunition, it no longer engages prey and flees attackers towards that merchant. 68 engine tests,
421 patched ArchCore tests, `sim bots` 16/16, live run with 20 bots (the three archers created without arrows buy 1000
and hunt again, no error).

## Non publié — 2026-12-12 (portails)

- **Portails** (`ArchBot.Portals`) : un bot autonome qui cherche un terrain de chasse de son niveau peut prendre un
  portail, quand aucun terrain n'est joignable à pied ou que la marche serait au moins 1,5 fois plus longue : il marche
  jusqu'au portail de départ, paie le trajet, puis rejoint à pied le terrain le plus proche de l'arrivée. Un trajet
  refusé ou un portail injoignable écarte le terrain dix minutes.
- Adaptateur `archcore/portals.rs` : trajets du client recensés (groupes visés, arrivées ; châteaux, zones de combat
  entre joueurs et points de retour seul écartés), trois itinéraires au plus proposés par bot (race admise aux deux
  bouts), passage par les paquets du client (0x31 op 4 puis op 0) ; prix, taxe, portée et combat restent ceux du
  serveur. `merchant::approach_at` généralise l'abord d'un PNJ à tout point.
- Trajets en portail comptés dans `/bot stats` et le statut d'un bot ; `MaxTravelUnits` borne aussi la marche d'un
  itinéraire par portail.
- Vérifié : ArchBot 65 tests (3 scénarios de plus), ArchCore patché 421 tests, `sim bots` 16/16 ; 20 bots sur le
  serveur de test : 9 trajets payés vers deux terrains lointains, arrivée à moins de 1500 unités du terrain, chasse
  sur place, aucun refus, 0 erreur. Patch d'ArchCore inchangé.

EN — Portals: an autonomous bot looking for a hunting ground of its level may take a portal when no ground can be
reached on foot, or when walking would be at least 1.5 times longer: it walks to the departure portal, pays the fee,
then walks from the arrival to the nearest suitable ground. A refused trip or an unreachable portal sets the ground
aside for ten minutes. New key `ArchBot.Portals`. 65 engine tests, 421 patched ArchCore tests, `sim bots` 16/16, live run with 20 bots (9 paid
trips, hunting on arrival, no refusal, no error).

## Non publié — 2026-12-11 (réparation)

- **Réparation** (`ArchBot.Repairs`, `ArchBot.RepairBelowPercent`) : un bot autonome dont un objet porté n'a plus que
  20 % de sa durabilité (et qui peut payer, avec une place dans son sac) va chez le réparateur le plus proche
  (forgeron, éleveur), fait réparer son équipement usé, puis retourne à son terrain de chasse. Course prioritaire sur
  celle du marchand, avec son propre délai.
- Adaptateur `archcore/repairs.rs` : réparateurs recensés (fonction 17), état de l'équipement porté et prix de
  réparation du client ; ArchCore ne réparant que le sac, chaque objet usé est rangé, réparé par la demande du client
  (0x34, coût taxe comprise), puis porté de nouveau.
- Réparations comptées dans `/bot stats` et le statut d'un bot.
- Vérifié : ArchBot 62 tests (2 scénarios de plus), ArchCore patché 421 tests, `sim bots` 16/16 ; 10 bots à
  l'équipement usé sur le serveur de test : 8 passages chez 4 réparateurs, tout porté de nouveau à pleine durabilité,
  0 erreur. Patch d'ArchCore inchangé.

EN — Repairs: an autonomous bot whose worn gear drops to 20% durability (and that can pay, with a free bag slot)
walks to the nearest repairer (blacksmith, breeder), has its worn gear repaired, then returns to its hunting ground.
Since ArchCore only repairs bag items, each worn item is taken off, repaired with the client's request (0x34, cost
including tax) and worn again. New keys `ArchBot.Repairs` and `ArchBot.RepairBelowPercent`. 62 engine tests, 421
patched ArchCore tests, `sim bots` 16/16, live run with 10 bots (8 repairs, everything worn again, no error).

## Non publié — 2026-12-11 (soins et renforcements)

- **Soutien** (`ArchBot.HealAllies`, `ArchBot.Buffs`) : un bot soigne le plus blessé, lui-même ou un allié (membre de
  son groupe, maître d'un compagnon), avec ses soins « sur un ami » ou de groupe, et entretient ses renforcements et
  ceux de ses alliés, relancés seulement quand leur effet (ou un effet de leur famille) prend fin. Il s'arrête avant
  d'incanter et ne bouge plus tant que l'incantation dure ; un allié hors de portée est rejoint.
- Moteur : `src/combat/support.rs` ; `SkillView` (ami, groupe, renforcement, zone, durée, famille), effets portés et PV
  des joueurs vus. Adaptateur : description des compétences (un sort à durée sans effet réel, comme Invincible State,
  n'est pas un renforcement), effets portés, trace `[archbot] X lance Y sur Z` avec `ARCHCORE_TRACE=1`.
- Soins d'allié et renforcements comptés dans `/bot stats` et le statut d'un bot.
- Vérifié : ArchBot 60 tests (3 scénarios de plus), ArchCore patché 421 tests, `sim bots` 16/16 ; 10 bots sur le
  serveur de test : Speed Attack lancé une fois et pas relancé tant qu'il dure. Soin d'un allié vérifié en simulation
  seulement. Patch d'ArchCore inchangé.

EN — Support: a bot heals the most wounded, itself or an ally (party member, companion's master), with its friend or
party heals, and keeps its buffs and its allies' up, recasting only when the effect (or one of its family) ends. It
stops before casting and stays still while casting; an out-of-range ally is approached. Timed skills with no real
effect (Invincible State) are not treated as buffs. New keys `ArchBot.HealAllies` and `ArchBot.Buffs`. 60 engine
tests, 421 patched ArchCore tests, `sim bots` 16/16; ally healing verified in simulation only.

## Non publié — 2026-12-11 (marchands)

- **Marchands** (`ArchBot.Shopping`, `ArchBot.PotionStock`) : un bot autonome qui n'a plus que le quart de ses potions
  de vie (et de quoi en racheter cinq), ou dont le sac est presque plein d'objets sans usage, va chez le marchand le
  plus proche qui vend une potion à sa mesure. Il n'engage plus de nouvelle proie en route, y vend son butin sans usage,
  rachète des potions de vie (et de mana pour un lanceur de sorts), puis retourne à son terrain de chasse.
- Adaptateur `archcore/merchant.rs` : marchands de potions recensés, objets sans usage (ni potions, ni consommables,
  ni objets de quête, d'événement ou payants, ni équipement meilleur que le sien), passage par les paquets du client
  (0x32) : prix, taxe, portée et place dans le sac du serveur.
- Passages au journal, dans `/bot stats` et dans le statut d'un bot.
- Vérifié : ArchBot 54 tests (3 scénarios de plus), ArchCore patché 420 tests, `sim bots` 16/16 ; 10 bots 6 min sur le
  serveur de test : 29 marchands, 7 passages chez 3 marchands, 0 erreur. Patch d'ArchCore inchangé.

EN — Merchants: an autonomous bot low on health potions, or with a bag nearly full of useless items, walks to the
nearest merchant selling a potion it can drink, sells its useless loot, buys potions (and mana potions for casters) and
returns to its hunting ground. The adapter replays the client's shop packets, so the server's prices, tax, range and
bag rules apply. New keys `ArchBot.Shopping` and `ArchBot.PotionStock`. 54 engine tests, 420 patched ArchCore tests,
`sim bots` 16/16, 6-minute live run with 10 bots (7 shop visits, no error).

## Non publié — 2026-12-11 (terrains de chasse)

- **Terrains de chasse par niveau** (`ArchBot.HuntingGrounds`, `ArchBot.MaxTravelUnits`) : l'adaptateur range les points
  d'apparition des monstres en terrains (cases de 3000 unités, niveaux comptés sur un bloc de 3 × 3 cases,
  `archcore/grounds.rs`) et propose à chaque bot autonome les trois plus proches qui conviennent à son niveau (six
  monstres de sa fenêtre au moins, pas dominés par des plus forts). Après trois explorations de suite sans proie à sa
  mesure, le cerveau part à pied vers l'un d'eux par étapes de 8000 unités ; à l'arrivée, il en fait son centre de
  chasse. Un terrain inaccessible est écarté dix minutes après trois étapes manquées. Un bot de haut niveau ne reste
  plus près de son village.
- Départs écrits au journal (« part chasser vers … »), comptés dans `/bot stats` et dans le statut d'un bot.
- Vérifié : ArchBot 51 tests (3 scénarios de plus : voyage, terrain inaccessible, option désactivée) ; ArchCore patché
  420 tests (1 de plus pour les terrains) ; `archcore sim bots` 16 PASS sur 16 ; 10 bots 5 min sur le serveur de test :
  14 524 terrains, 4 départs de 12 000 à 15 000 unités, trois bots arrivés, 0 erreur. Le patch d'ArchCore ne change pas.

EN — Hunting grounds by level: the adapter groups monster spawn points into grounds and offers each autonomous bot the
nearest ones that suit its level; after three explorations with no fitting prey, the bot walks there in 8,000-unit legs
and hunts around it; an unreachable ground is set aside for ten minutes. New keys `ArchBot.HuntingGrounds` and
`ArchBot.MaxTravelUnits`. 51 engine tests, 420 patched ArchCore tests, `sim bots` 16/16, 5-minute live run with 10 bots.

## Non publié — 2026-12-11

ArchCore `aa56905` (30 commits après `7b94e5b` : langues et traductions des quêtes et des textes du client, règles de
l'épisode 8, compensations).

- Patch ArchCore régénéré pour `aa56905` : mêmes 12 fichiers, mêmes lignes ajoutées et retirées (121 / 9). Seul
  `tools/sim.rs` ne s'appliquait plus (liste des modules allongée : `mod compensation;`, `CHOOSE_COMPENSATION`) : le
  module `bots` y est déclaré après `mod compensation;`. Ailleurs, seuls des numéros de ligne ont bougé ; l'adaptateur
  compile tel quel, sans avertissement.
- Vérifié : ArchBot 48 tests ; ArchCore patché, 419 tests (feature `archbot`) ; `archcore sim bots` sur le serveur de
  test, 16 PASS sur 16 (création, visibilité, déplacement, compagnon, combat, métriques, départ) ; `sim lang` et
  `sim quest` OK avec le même exécutable ; journal du serveur sans erreur.
- Docs : révision d'ArchCore visée (README, installation, limites, modifications d'ArchCore, tests) ; la branche
  `archbot` d'ArchCore n'existe plus, la mention est retirée.

EN — Patch updated for ArchCore `aa56905`: same 12 files (121 / 9); only the module list of `tools/sim.rs` had moved.
48 ArchBot tests and 419 patched ArchCore tests passed; `archcore sim bots` on the test server: 16/16 PASS; `sim lang`
and `sim quest` OK with the same binary.

## Non publié — 2026-11-24

ArchCore `7b94e5b` (règles de l'épisode 8 : caractéristiques, esquive, effets, objets, sauvegarde ; migration
`202611231000_points_et_mort`).

- Patch ArchCore régénéré pour `7b94e5b` : mêmes 12 fichiers, mêmes lignes ajoutées et retirées (121 / 9). Seule la
  fin d'`admit` change de contexte (pénalité de retour en ville d'un personnage enregistré mort, avant `Ok(true)`).
  L'adaptateur compile tel quel : il ne construit ni `Player`, ni `Effect`, ni `Defender`, et n'appelle ni
  `effects::push`, ni `effects::guard`, ni `combat::player_guard`.
- Vérifié : ArchBot 48 tests ; ArchCore patché, 388 tests (feature `archbot`) ; serveur de test ArchHome 2 min (migration appliquée, 15 bots en jeu qui chassent, 0 erreur et 0 avertissement, arrêt propre par le launcher, « arrêt terminé »).

EN — Patch updated for ArchCore `7b94e5b` (Episode 8 rules): same 12 files, only the end of `admit` moved; the
adapter builds unchanged. 48 ArchBot tests and 388 patched ArchCore tests passed; 2-minute ArchHome test server run (migration applied, 15 hunting bots, no error or warning, clean stop through the launcher).

## Non publié — 2026-11-23

ArchCore `3dd6fe1` (World.CreatureSpeed pour la vitesse des animaux ; plus de fausse annulation d'échange à la sortie
d'un joueur).

- Patch ArchCore régénéré pour `3dd6fe1` : mêmes 12 fichiers, mêmes lignes ajoutées et retirées (121 / 9). Seul le
  contexte change : `remove_player` appelle `trade::cancel_if_trading` (le patch la rend toujours `pub(crate)`) ;
  ArchBot n'appelle pas `trade::cancel` lui-même, un bot qui sort passe par `remove_player`.
- Vérifié : ArchBot 48 tests ; ArchCore patché, 385 tests (feature `archbot`) ; arrêt par le launcher ArchHome sur le serveur de test (15 bots puis le joueur sortis, plus d'annulation d'échange affichée, « arrêt terminé »).

EN — Patch updated for ArchCore `3dd6fe1` (World.CreatureSpeed, no more false trade cancellation on logout): same
12 files, context only. 48 ArchBot tests and 385 patched ArchCore tests passed; clean stop through the ArchHome launcher (15 bots then the player out, no trade cancellation shown, "arrêt terminé").

## Non publié — 2026-11-22

ArchCore `a8610ef` (arrêt propre du serveur : plus d'entrée en jeu, annonce, sortie de chaque joueur avec sa position).

- Patch ArchCore régénéré pour `a8610ef` : mêmes 12 fichiers, mêmes lignes ajoutées et retirées (121 / 9). Dans
  `server.rs`, `archbot::shutdown()` passe après le second Ctrl+C armé et avant `world::shutdown::run`, qui fait
  ensuite sortir les joueurs ; ailleurs, seuls des numéros de ligne changent.
- `archbot::shutdown()` met la population visée à 0 avant de faire sortir les bots : la boucle d'IA tourne encore
  pendant la seconde d'annonce d'ArchCore et faisait rentrer un bot, sorti ensuite comme un joueur.
- Vérifié : ArchBot 48 tests ; ArchCore patché, 384 tests (feature `archbot`) ; arrêt par le launcher ArchHome 0.3.8 sur le serveur
  de test (bots et joueur sortis, aucun bot rentré pendant l'arrêt, « arrêt terminé »).

EN — Patch updated for ArchCore `a8610ef` (clean server shutdown): `archbot::shutdown()` runs before
`world::shutdown::run`; same 12 files. On shutdown the target population drops to 0 first, so no bot re-enters
during ArchCore's one-second notice. 384 patched ArchCore tests passed; clean stop through the ArchHome 0.3.8
launcher on the test server; 48 ArchBot tests.

## Non publié — 2026-11-09

ArchCore `6b1bf96` (code de guilde 46, source Webzen : 3 235 quêtes, objets du monde à quêtes et ramassage op 11,
2 768 titres, 287 maîtrises, courbe d'expérience 1-121 en 64 bits ; Gacha).

- Patch ArchCore régénéré pour `6b1bf96` : mêmes 12 fichiers, mêmes lignes ajoutées et retirées (121 / 9) ; seuls
  les numéros de ligne de `tools/sim.rs` et l'index de `world/combat.rs` changent.
- Expérience en 64 bits : la perception donne au moteur l'expérience du niveau, celle du niveau suivant et le cumul
  depuis le niveau 1 (`u64`, d'après `level_exp`) ; le cerveau compte niveaux gagnés, expérience gagnée et perdue
  (pénalité de mort) ; `/bot stats` et le statut d'un bot les affichent (« niveaux gagnés », « expérience gagnée »).
- Quêtes, titres et Gacha : ignorés par les bots, sans rien casser (voir `docs/LIMITATIONS.md`).
- Nouveau scénario `archcore sim bots … companion <compte> <mdp> <perso> [minutes]` : essai long d'un compagnon
  engagé par un joueur sans droits MJ, avec don de 5 000 000 000 points d'expérience vérifié par le statut.
- `/bot population n` fait aussi sortir les bots autonomes en trop quand la cible baisse : déconnexion comme un
  joueur (`remove_player` : groupe quitté, position enregistrée ; compteurs dans `archbot_character`, personnage rendu
  à la réserve), au calme d'abord, deux par tour au plus ; un bot en combat ou mort ne part qu'après 30 s sans bot au
  calme. Règle dans le moteur (`population::leavers`, testée). `sim bots load` attend le compte exact à chaque palier.
- Compétences exigeant une arme ou un bouclier que le bot ne tient pas (Dual Slash, Dual Shot, Flame Core…) : plus
  proposées au moteur (le serveur refusait chaque lancement : 2 840 refus en 11 min à 20 bots).
- Bot déplacé à plus de 36 000 unités de son centre d'exploration (MJ, portail, résurrection ailleurs) : il chasse
  là où il est au lieu de rester inactif (un but tiré autour d'un village lointain n'avait pas de chemin).
- Vérifié à part : arrêt propre par Ctrl+C (`archbot::shutdown`) ; 20 bots sortis, positions enregistrées.
- Vérifié : ArchBot 48 tests ; ArchCore patché 366 + 11 tests ; essai de 17 min sur le serveur de test 11102 / 11108
  (12 à 20 bots autonomes, 1 compagnon) : 16/16, 8/8, 360 victoires, 2 morts et résurrections, 0 erreur du
  module, 0,08 % de CPU en moyenne (`docs/TESTS.md` § 3 bis).

EN — Patch and adapter updated for ArchCore `6b1bf96`; 64-bit experience in the perception, brain statistics and
metrics; quests, titles and Gacha ignored by bots; `/bot population` now also logs surplus bots out cleanly; skills
needing a weapon the bot does not hold are no longer tried; clean Ctrl+C shutdown verified; new long companion scenario; 48 engine tests, 366 + 11 ArchCore
tests and a 17-minute live test-server run passed (see `docs/TESTS.md` § 3 bis).

## Non publié — 2026-11-08

ArchCore `6912f16` (Gacha EP8, retour de bug n° 2).

- Patch ArchCore régénéré : `start_cast` reçoit aussi la position au sol (`ground`, compétences de zone lancées
  au sol, nouvelle dans `request_cast`) ; un bot passe `None`. Contexte de `sim.rs` mis à jour (`sim bug2`).
- Intégré à HomeRPG ArchLord 0.3.1.

## Non publié — 2026-11-03

ArchCore `f2ffef3` (valeurs de l'épisode 8).

- Patch ArchCore régénéré pour `f2ffef3` : mêmes 12 fichiers et mêmes points d'accroche ; seul le contexte de
  `main.rs` changeait (ligne `USAGE`, nouvelles commandes `export-client-tables` et `migrate-ep8`).
- Adaptateur : `party::on_management` prend maintenant le contexte du monde (`WorldCtx`) ; il est passé par
  `actions::accept_party_invitation`, `chat::direct` et `chat::hire_named`. Objets au sol : `owner` est
  devenu `Option<u32>` (`None` : or jeté par un joueur, à tous) ; la perception suit la règle de ramassage
  d'ArchCore.
- Vérifié : ArchCore 343 tests et ArchBot 45 tests avec le patch ; intégré à HomeRPG ArchLord 0.3.0.

## 0.1.0 — 2026-11-02

Première version.

- Moteur `archbot` (crate pure) : machine à états (Idle, Exploring, Following, Combat, Fleeing, Recovering,
  Looting, Dead, Resurrecting), A* sur la grille du terrain avec lissage et détection de blocage, ciblage,
  survie (fuite, potions, repos), profils de classe, formations de groupe, commandes de discussion,
  population, métriques, configuration validée. 45 tests.
- Adaptateur ArchCore : bots = vrais `Player` sur session détachée ; création des comptes et personnages ;
  perception depuis `WorldState` ; actions par les fonctions d'ArchCore ; `/bot …`, chuchotements, `/p` ;
  table `archbot_character` ; scénarios `archcore sim bots` et `sim bots load`.
- Patch ArchCore (12 fichiers, points d'accroche seulement), `archbot.conf.dist`, documentation.
- Vérifié : 16/16 points de bout en bout à travers le vrai protocole sur un serveur de test ; test de charge
  et client ArchLord réel : voir `docs/TESTS.md`.
