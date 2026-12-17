# Limitations connues et fonctionnalités futures

## Limitations (v0.1)

- **Pas de vérification avec le client ArchLord réel** : seulement avec le client simulé d'ArchCore.
- **Charge** : mesurée jusqu'à 200 bots sur un poste de bureau, une minute par palier (voir TESTS.md § 3). Rien n'est
  garanti au-delà, ni sur une machine plus modeste.
- **Marchands** : un bot autonome rachète des potions de vie (et de mana pour un lanceur de sorts) et vend son butin
  sans usage, rachète flèches ou carreaux s'il tire à l'arc ou à l'arbalète, et fait réparer son équipement porté usé
  chez un réparateur (forgeron, éleveur), et achète chez les marchands d'armes et d'armures les pièces qui valent
  nettement mieux (10 % au moins) que celles qu'il porte (quatre au plus par passage, la moitié de sa bourse au plus, 80 % pour un emplacement encore vide, un passage tous les quarts
  d'heure) ; il n'achète pas de parchemins. La valeur d'une pièce (`archbot::gear`) vient de tout ce
  que l'exemplaire apporte (modèle, renforcement, pierres et runes serties, options), avec des poids choisis pour
  ArchBot. Les options à déclenchement comptent à leur effet moyen, sans voir la défense des monstres ni les bonus
  des autres pièces (des dégâts critiques en plus sans chance de critique sur la même pièce ne valent rien).
  Ne comptent pas : les compétences des runes, la vitesse de déplacement, l'incantation et la relance, la portée,
  l'expérience, l'or et le butin en plus, la pénétration et les résistances aux éléments en pour cent. Les pour cent
  (PV, PM, dégâts) sont calculés sur le personnage sans équipement : un peu moins que leur effet réel. Le marchand ou le réparateur choisi est le plus proche à vol d'oiseau, à
  pied, sans portail. Un compagnon n'y va que si la boutique est à 3000 unités de son maître (en ville) et ne
  voyage jamais loin de lui : un maître qui ne passe jamais près d'un marchand d'armes, d'un marchand de potions ou d'un
  réparateur laisse son compagnon sans leurs services (dans un même village, ils sont souvent à plus de 3000 unités
  l'un de l'autre). Un archer sans munitions va jusqu'au marchand qui en vend
  le plus proche, jusqu'à trois fois `MaxTravelUnits` ; plus loin, ou sans de quoi en payer cent, il ne chasse plus :
  il fuit qui l'attaque et explore. Les flèches et carreaux coûtent 0,1 pièce dans les données ; ArchCore importe ce
  prix arrondi à 0, ils sont donc gratuits pour l'instant (à corriger côté ArchCore). Un objet du sac usé n'est pas réparé (seulement ce qui est porté).
- **Quêtes** : un bot autonome prend des quêtes de chasse (monstres à tuer, objet qu'ils laissent), de ramassage
  sur un objet du monde (op 11) et de messager (parler à un PNJ, lui porter l'objet remis au départ) ; l'objet à
  rapporter qui se vend en or chez un marchand (potion, arme, nourriture) est acheté juste avant la remise ; celui qui
  se récolte sur des cadavres (cuir, corne, dent…) est récolté, après l'apprentissage de Collection Skill et l'achat du
  couteau ; celui qui se cuisine ou se distille est fabriqué (compétence, recette et outil achetés, matériaux achetés
  ou récoltés). 3 019 des 3 235 quêtes de Webzen ; restent hors de portée les objets qu'aucune source ne donne (61),
  les flèches et carreaux à prix nul (4) et les recettes au-dessus du niveau 5 de compétence (7 quêtes : il y
  faudrait des milliers de fabrications) : une suite de quêtes s'arrête à la première de ces étapes. Pour une
  recette au-dessus de sa compétence (jusqu'au niveau 5), le bot s'entraîne : il fabrique des recettes de son niveau
  (celle à laquelle il manque le moins de matériaux, achetée s'il le faut), dont les produits restent dans son sac
  comme du butin ; la quête n'est pas abandonnée tant que l'expérience de fabrication ou de récolte monte. Monter au
  niveau 5 demande environ 140 fabrications réussies, soit des heures de jeu. Un échec (30 %) perd les matériaux et
  le bot les réunit de nouveau. Un membre d'un groupe de bots suit son chef et ne prépare rien pendant le groupe. Le bot récolte au niveau de sa compétence (les objets des niveaux plus hauts viennent avec
  l'expérience de récolte) et garde les matériaux récoltés en trop comme du butin. Les 51 objets du monde qui donnent ou reprennent des
  quêtes (toutes de niveau 28 ou plus) servent comme les PNJ. Un bot
  avancé recommence les suites à leur début (monstres faibles compris). Les quêtes que le jeu propose sans PNJ
  (`Self_Quest`, dans le journal du personnage) passent en premier ; celles qui n'ont pas de monstre à tuer ne sont prises
  que si tout se fait à moins de 40 000 unités. Il choisit le PNJ le plus proche (à vol d'oiseau) qui en propose une de
  son niveau, prend la première récompense au choix, ne lit pas les dialogues et ne suit pas les quêtes à l'écran.
  Les compagnons n'en prennent pas.
- **Pas de PvP, pas de montures, pas de guildes** pour les bots ; pas de parchemin de retour ni de téléportation hors
  des portails.
- **Titres et Gacha** : un bot ne choisit, n'équipe ni ne poursuit aucun titre (les compteurs d'ArchCore
  avancent seuls, sans objectif accepté rien n'est enregistré) et ne tire jamais au Gacha ; les tickets ou
  objets de Gacha ramassés restent dans son sac. Seules les potions (`potion` du catalogue) sont bues.
- **Soins et renforcements** : un bot soigne les membres de son groupe et le maître d'un compagnon, et entretient
  ses renforcements et les leurs, mais sans rôle (tank, soigneur) ni rotation : le soin du plus blessé d'abord, puis
  l'attaque, puis les renforcements. Un allié étourdi ou ralenti est purgé par un bot qui connaît Disentangle (Hunter,
  niveau 56 : testé dans le moteur seulement). La résurrection d'autrui (Redemption) n'est donnée à aucune classe par les
  données ; les zones au sol amies ne sont pas utilisées. Le soin d'un allié n'est vérifié qu'en monde simulé (le premier soin de groupe des données, Distribute,
  est une compétence du Scion de niveau 8).
- **Groupes de bots** : des bots autonomes proches (5 000 unités) et de niveaux voisins (3 niveaux d'écart au plus)
  forment des groupes de `BotPartySize` membres, des rôles variés d'abord, un tank pour chef s'il y en a un. Le chef
  vit sa vie de bot autonome (sans portail) ; les autres le suivent en compagnons défensifs (sa cible, sa défense),
  sans courses, quêtes ni portails pendant ce temps. Rôles en combat : un chef tank attaque d'abord ce qui s'en prend
  à un membre, les dégâts attendent qu'il ait engagé, un soigneur soigne dès 80 % ; pas de provocation (aucun
  personnage ne possède Provoke dans les données), et un groupe sans tank combat comme avant. Un groupe dure
  `BotPartyMinutes` et un membre le quitte s'il n'a plus de potions ou de place dans son sac, ou s'il perd le chef de
  vue (mort, téléportation).
- **Village de départ des DragonScion** : rien à chasser sur ce continent pour les niveaux 1 à 17. Les données d'origine
  décrivent bien des monstres de niveau 1 à 10 pour ce village, mais sans leur position, et les quêtes qui les
  demandent ne peuvent pas être faites. Le bot fait les autres (présentation du village, premières compétences, armure,
  marchand, forgeron) et s'achète une à trois pièces d'armure avant de partir. Un vrai joueur DragonScion a le même problème. Le bot part par trois portails
  gratuits vers la ville de Tulan, puis marche 140 000 à 200 000 unités : environ dix minutes sans combattre, au milieu de
  monstres souvent plus forts que lui. Mort en route, il ressuscite le plus souvent à Tulan et refait le trajet. Il
  trouve peu d'équipement pour sa race ailleurs, boit plus de potions par victoire, gagne peu et meurt plus que les
  autres. En 30 min, quatre bots sur vingt font environ 80 % des victoires ; les autres sont encore en route ou meurent
  en chemin. `ArchBot.Classes` permet de ne pas en créer.
- **Longs trajets** : le chemin contourne le relief et, quand un détour existe, les monstres agressifs trop forts ; il
  traverse leur zone s'il n'y a pas d'autre passage. Leur zone est estimée (un rond autour du point d'apparition) : un
  bot de bas niveau peut encore être attaqué en route.
- **Compétences de zone, invocations, états spéciaux** : lancées comme des compétences offensives
  ordinaires, sans tactique propre.
- **Terrains de chasse** : tirés des seuls points d'apparition (cases de 3000 unités, blocs de 3 × 3) ; le voyage se
  fait à pied, par étapes de 8000 unités, ou par trois portails au plus (six en recherche élargie ; le portail suivant à 8000 unités au plus de
  l'arrivée précédente ; pas de châteaux, de zones de combat entre joueurs (sauf en passant, en recherche élargie) ni de points de retour seul, pas de
  parchemins de retour) : un terrain derrière une mer, dans un donjon ou derrière un passage que la carte des segments
  ne connaît pas, sans portail qui y mène, est essayé puis écarté dix minutes. L'itinéraire est le moins long à pied
  (2000 unités comptées par trajet de plus), sans tenir compte du prix tant que tout l'itinéraire est payable avec 30 %
  de marge pour la taxe ; un bot qui n'a plus de quoi payer un trajet suivant chasse là où il est arrivé. Les
  compagnons ne prennent pas de portail (ils suivent leur maître, qui peut en prendre un). Le centre de
  chasse trouvé n'est pas enregistré en base : après un redémarrage, le bot repart de son village et retrouve un
  terrain au bout de trois explorations sans proie. Un bot déplacé à plus de 36 000 unités (MJ, portail) chasse là où
  il est.
- **Un personnage au modèle 1724 (Scion)** est signalé par `archcore db-check` comme « modèle inconnu »
  (table `character_template`) : limitation du contrôle d'ArchCore, le modèle est bien jouable.
- **Patch d'ArchCore** : écrit pour le commit `aa56905` de la branche `Core` ; à rejouer à la main si le
  serveur évolue.
- **Baisse de population** : les bots en trop partent au calme d'abord ; un bot sans cesse en combat peut
  rester jusqu'à 30 s de plus.
- Les bots parlent français (réponses aux ordres) ; pas de localisation. Avec le pont Claude, leurs réponses libres
  suivent la langue du joueur.
- Pont Claude : chaque réponse est une requête payante, envoyée à Anthropic avec le texte du joueur ; elle n'arrive
  qu'après quelques secondes (réflexion du modèle). Le bot ne voit que son état résumé (pas la carte, les quêtes ni
  l'inventaire) et peut se tromper sur le jeu. Essayé contre une fausse API locale seulement (aucune clé sur le
  poste de test) : jamais contre l'API réelle.

- **Poches fermées** : un bot qui suit un allié ou un monstre dans une poche y entre de nouveau, puis en ressort.
- **Prudence** (`LearnFromDeaths`) : les lieux évités, les fuites et les crans ne sont pas enregistrés en base ; ils repartent de zéro
  à la déconnexion du bot ou au redémarrage du serveur. Un bot évite un terrain, pas une route : il peut traverser un
  lieu où il est mort pour aller plus loin. Le trajet en portail ne propose qu'un terrain par arrivée ; s'il est évité,
  l'itinéraire est écarté.
- **Remise à zéro** (`ResetLevel`, `/bot reset`) : le bot est remplacé par un autre personnage (nom, classe et race
  changent), pas ramené au niveau 1. Les personnages supprimés restent en base, marqués supprimés, avec leurs objets et
  leur compte, comme après une suppression par un joueur ; rien ne les purge.

## Fonctionnalités futures

- Recettes au-dessus du niveau 5 de compétence ; parchemins de destination fixe (« Tullan Passport »…), absents des
  boutiques et du butin.
- Provocation par le tank et résurrection des alliés, si les données les accordent un jour à une classe.
- Ordres compris en langage naturel (le pont Claude ne fait que répondre ; les ordres restent des mots exacts).
