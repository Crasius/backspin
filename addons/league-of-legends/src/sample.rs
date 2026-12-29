//! Invented matches of an invented player, for a demo library and the tests: two weeks of
//! evenings with every way a match can end. No name in it is a real account.

use backspin::prelude::*;
use backspin::test::{Sample, TestApp};
use kit_matches::sample::{Cut, play};
use kit_matches::{Detail, Kda, Kill, Match, MatchGame, Outcome, Part, Player, Stat, Team, Thing};

use crate::{League, live};

/// The library of somebody who played until shortly before `now`.
pub fn sample(now: Time) -> Sample {
    let mut app = TestApp::<League>::named(League::GAME);
    let mut played = matches();
    // The oldest first, as they were played.
    played.sort_by_key(|own| std::cmp::Reverse(own.minutes_ago));
    for (at, own) in played.iter().enumerate() {
        let (of, detail, cuts) = own.told(now, at);
        play(&mut app, &of, &detail, &cuts);
    }
    app.sample()
}

/// A match in short.
struct Played {
    champion: usize,
    mode: &'static str,
    minutes_ago: i64,
    length: Span,
    outcome: Outcome,
    kda: Kda,
    minions: u32,
    is_blue: bool,
    clips: &'static [Clipped],
}

/// A clip: the minute and second it begins at, its seconds, and what happens in it as second,
/// part and the other's place in the enemy team.
struct Clipped(i64, i64, i64, &'static [(i64, Part, usize)]);

use Part::{Assist, Death, Kill as Killed};

const DAY: i64 = 24 * 60;

#[expect(clippy::too_many_lines, reason = "a table, a match each")]
fn matches() -> Vec<Played> {
    let won = Outcome::Won;
    let lost = Outcome::Lost;
    let of = |champion, mode, minutes_ago, length, outcome, kda: [u32; 3], minions, clips| Played {
        champion,
        mode,
        minutes_ago,
        length,
        outcome,
        kda: Kda::new(kda[0], kda[1], kda[2]),
        minions,
        is_blue: minutes_ago % 2 == 0,
        clips,
    };
    vec![
        of(
            0,
            "Ranked Solo",
            40,
            secs(31 * 60 + 12),
            won,
            [12, 3, 9],
            241,
            &[
                Clipped(6, 10, 24, &[(14, Killed, 1)]),
                Clipped(14, 2, 31, &[(12, Killed, 1), (16, Killed, 0), (22, Killed, 4)]),
                Clipped(22, 40, 28, &[(9, Assist, 2), (17, Killed, 3)]),
                Clipped(
                    29,
                    20,
                    42,
                    &[
                        (8, Killed, 3),
                        (13, Killed, 4),
                        (19, Killed, 1),
                        (25, Killed, 0),
                        (36, Killed, 2),
                    ],
                ),
            ],
        ),
        of(
            2,
            "Ranked Solo",
            95,
            secs(27 * 60 + 40),
            lost,
            [4, 7, 6],
            168,
            &[
                Clipped(9, 30, 26, &[(11, Killed, 0), (21, Death, 3)]),
                Clipped(19, 5, 22, &[(12, Killed, 2)]),
            ],
        ),
        of(0, "Ranked Solo", 150, secs(3 * 60 + 5), Outcome::Remake, [0, 0, 0], 14, &[]),
        of(
            1,
            "Ranked Solo",
            200,
            secs(38 * 60 + 51),
            won,
            [9, 5, 14],
            212,
            &[
                Clipped(11, 15, 25, &[(13, Killed, 1), (18, Killed, 4)]),
                Clipped(25, 48, 33, &[(9, Assist, 0), (15, Killed, 0), (24, Killed, 3)]),
                Clipped(
                    37,
                    30,
                    36,
                    &[(12, Killed, 2), (17, Killed, 1), (23, Killed, 4), (28, Killed, 3)],
                ),
            ],
        ),
        of(
            5,
            "ARAM",
            DAY + 30,
            secs(18 * 60 + 22),
            won,
            [17, 9, 31],
            61,
            &[
                Clipped(5, 12, 30, &[(10, Killed, 0), (16, Killed, 2), (20, Assist, 1)]),
                Clipped(
                    12,
                    44,
                    38,
                    &[(9, Killed, 4), (15, Killed, 3), (23, Killed, 1), (33, Death, 0)],
                ),
            ],
        ),
        of(
            6,
            "ARAM: Mayhem",
            DAY + 62,
            secs(14 * 60 + 9),
            lost,
            [11, 12, 19],
            38,
            &[Clipped(8, 3, 27, &[(12, Killed, 3), (18, Killed, 2)])],
        ),
        of(
            3,
            "Arena",
            DAY + 110,
            secs(19 * 60 + 33),
            Outcome::Place { place: 2, won: true },
            [8, 4, 5],
            0,
            &[
                Clipped(7, 20, 21, &[(12, Killed, 2)]),
                Clipped(15, 9, 26, &[(9, Killed, 0), (17, Killed, 1)]),
            ],
        ),
        of(
            4,
            "Arena",
            DAY + 150,
            secs(9 * 60 + 2),
            Outcome::Place { place: 7, won: false },
            [2, 5, 1],
            0,
            &[Clipped(4, 31, 20, &[(13, Killed, 3)])],
        ),
        of(
            1,
            "Ranked Flex",
            3 * DAY + 20,
            secs(52 * 60 + 47),
            won,
            [15, 6, 11],
            356,
            &[
                Clipped(10, 0, 24, &[(12, Killed, 1)]),
                Clipped(18, 33, 30, &[(10, Killed, 3), (17, Killed, 4)]),
                Clipped(33, 12, 29, &[(11, Killed, 0), (20, Death, 2)]),
                Clipped(41, 50, 35, &[(12, Killed, 2), (18, Killed, 1), (25, Killed, 0)]),
                Clipped(51, 58, 45, &[(14, Killed, 4), (22, Killed, 3), (31, Assist, 1)]),
            ],
        ),
        of(
            2,
            "Ranked Flex",
            3 * DAY + 90,
            secs(24 * 60 + 18),
            lost,
            [2, 8, 3],
            139,
            &[Clipped(13, 26, 23, &[(13, Killed, 4)])],
        ),
        of(
            7,
            "Normal",
            5 * DAY + 45,
            secs(29 * 60 + 4),
            won,
            [3, 2, 21],
            31,
            &[
                Clipped(16, 40, 28, &[(10, Assist, 0), (14, Assist, 1), (19, Killed, 4)]),
                Clipped(27, 55, 25, &[(12, Assist, 2), (16, Assist, 3)]),
            ],
        ),
        of(
            0,
            "Quickplay",
            5 * DAY + 100,
            secs(21 * 60 + 36),
            Outcome::Unknown,
            [6, 4, 4],
            151,
            &[Clipped(12, 8, 26, &[(12, Killed, 2), (19, Killed, 0)])],
        ),
        of(
            4,
            "Swiftplay",
            9 * DAY + 60,
            secs(16 * 60 + 55),
            won,
            [10, 1, 7],
            118,
            &[Clipped(9, 17, 32, &[(11, Killed, 1), (17, Killed, 3), (24, Killed, 0)])],
        ),
        of(
            3,
            "Ranked Solo",
            12 * DAY + 80,
            secs(35 * 60 + 26),
            lost,
            [7, 6, 8],
            277,
            &[
                Clipped(20, 21, 27, &[(13, Killed, 2), (18, Killed, 4)]),
                Clipped(34, 10, 24, &[(9, Killed, 1), (20, Death, 0)]),
            ],
        ),
    ]
}

/// Champions with the name of their picture, and a build each.
const CHAMPIONS: [(&str, &str, usize); 14] = [
    ("Ahri", "Ahri", 0),
    ("Jinx", "Jinx", 1),
    ("LeeSin", "Lee Sin", 2),
    ("Yasuo", "Yasuo", 1),
    ("Zed", "Zed", 3),
    ("Lux", "Lux", 0),
    ("MonkeyKing", "Wukong", 2),
    ("Thresh", "Thresh", 4),
    ("Garen", "Garen", 2),
    ("Vi", "Vi", 2),
    ("Orianna", "Orianna", 0),
    ("Caitlyn", "Caitlyn", 1),
    ("Leona", "Leona", 4),
    ("Syndra", "Syndra", 0),
];

const BUILDS: [&[(i64, &str)]; 5] = [
    &[
        (6655, "Luden's Echo"),
        (3020, "Sorcerer's Shoes"),
        (4645, "Shadowflame"),
        (3157, "Zhonya's Hourglass"),
        (3089, "Rabadon's Deathcap"),
        (3135, "Void Staff"),
    ],
    &[
        (6672, "Kraken Slayer"),
        (3006, "Berserker's Greaves"),
        (3031, "Infinity Edge"),
        (3046, "Phantom Dancer"),
        (3036, "Lord Dominik's Regards"),
        (3072, "Bloodthirster"),
    ],
    &[
        (3078, "Trinity Force"),
        (3111, "Mercury's Treads"),
        (3053, "Sterak's Gage"),
        (6333, "Death's Dance"),
        (3026, "Guardian Angel"),
    ],
    &[
        (3142, "Youmuu's Ghostblade"),
        (3158, "Ionian Boots of Lucidity"),
        (6701, "Opportunity"),
        (3814, "Edge of Night"),
        (6694, "Serylda's Grudge"),
    ],
    &[
        (3190, "Locket of the Iron Solari"),
        (3047, "Plated Steelcaps"),
        (3109, "Knight's Vow"),
        (3075, "Thornmail"),
    ],
];

const PLAYERS: [&str; 9] = [
    "Paper Lantern",
    "Slow Tuesday",
    "Copper Kettle",
    "Mild Thunder",
    "Second Breakfast",
    "Lost Umbrella",
    "Quiet Gravel",
    "Night Bakery",
    "Seven Teacups",
];

fn champion(at: usize) -> Thing {
    let (id, name, _) = CHAMPIONS[at % CHAMPIONS.len()];
    live::champion(id, name)
}

/// The build of a champion after `length`: an item about every six minutes.
fn build(at: usize, length: Span) -> Vec<Thing> {
    let items = BUILDS[CHAMPIONS[at % CHAMPIONS.len()].2];
    let count = usize::try_from(length.millis() / mins(6).millis()).unwrap_or(0);
    items.iter().take(count).map(|(id, name)| live::item(*id, name)).collect()
}

impl Played {
    /// The champion of a place among the ten: the user is the first, 5 to 9 are the enemies.
    fn other(&self, turn: usize, place: usize) -> usize {
        let others = CHAMPIONS.len() - 1;
        match place {
            0 => self.champion,
            _ => (self.champion + 1 + (turn * 3 + place) % others) % CHAMPIONS.len(),
        }
    }

    fn told(&self, now: Time, turn: usize) -> (Match, Detail, Vec<Cut>) {
        let started = now - mins(self.minutes_ago) - self.length;
        let mut kills = Vec::new();
        let mut cuts = Vec::new();
        for (count, Clipped(minute, second, length, happens)) in self.clips.iter().enumerate() {
            let from = secs(minute * 60 + second);
            for (at, part, enemy) in *happens {
                let clock = from + secs(*at);
                let user = champion(self.champion);
                let enemy = champion(self.other(turn, 5 + enemy));
                let friend = champion(self.other(turn, 1 + kills.len() % 4));
                let (killer, victim, helpers) = match part {
                    Killed if kills.len() % 3 == 0 => (user, enemy, vec![friend]),
                    Killed => (user, enemy, Vec::new()),
                    Death => (enemy, user, Vec::new()),
                    Assist => (friend, enemy, vec![user]),
                };
                kills.push(Kill {
                    at: started + clock,
                    clock,
                    part: *part,
                    killer: Some(killer),
                    victim,
                    helpers,
                    ..Kill::default()
                });
            }
            let is_first = turn == 0 && count == 0;
            cuts.push(Cut {
                from,
                length: secs(*length),
                origin: if is_first { Origin::Hotkey } else { Origin::Auto },
                is_favourite: happens.len() > 3,
                moments: Vec::new(),
            });
        }
        live::name_runs(&mut kills);
        let teams = self.teams(turn);
        let team_kills =
            teams.first().map_or(0, |team| team.players.iter().map(|one| one.kda.kills).sum());
        let mut stats = live::numbers(self.minions, self.length, self.kda, team_kills);
        if self.minions == 0 {
            stats.retain(|own| !own.label.starts_with("CS"));
        }
        let of = Match {
            who: champion(self.champion),
            mode: self.mode.to_owned(),
            started,
            length: self.length,
            outcome: self.outcome,
            kda: self.kda,
            items: build(self.champion, self.length),
            stats: stats.into_iter().collect::<Vec<Stat>>(),
            ..Match::default()
        };
        (of, Detail { teams, kills }, cuts)
    }

    fn teams(&self, turn: usize) -> Vec<Team> {
        let seed = u32::try_from(turn).unwrap_or(0) * 7;
        let player = |place: usize| {
            let who = self.other(turn, place);
            if place == 0 {
                return Player {
                    name: "Backspin Player".to_owned(),
                    who: champion(who),
                    kda: self.kda,
                    line: format!("{} CS", self.minions),
                    items: build(who, self.length),
                    is_user: true,
                };
            }
            let of = seed + u32::try_from(place).unwrap_or(0) * 5;
            let is_short = self.length < mins(5);
            let count = |most: u32| if is_short { 0 } else { of % most };
            Player {
                name: PLAYERS[(turn + place) % PLAYERS.len()].to_owned(),
                who: champion(who),
                kda: Kda::new(count(9), count(8), count(13)),
                line: format!("{} CS", self.minions * (60 + of % 50) / 100),
                items: build(who, self.length),
                is_user: false,
            }
        };
        if self.mode == "Arena" {
            return vec![Team {
                name: "Players".to_owned(),
                players: (0..8).map(player).collect(),
            }];
        }
        let (own, other) = if self.is_blue { ("Blue", "Red") } else { ("Red", "Blue") };
        let team = |name: &str, places: std::ops::Range<usize>| Team {
            name: format!("{name} team"),
            players: places.map(player).collect(),
        };
        vec![team(own, 0..5), team(other, 5..10)]
    }
}
