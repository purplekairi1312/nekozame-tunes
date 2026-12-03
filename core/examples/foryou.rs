//! foryou TASTES.json: what For you would show for these tastes (each shelf's artists, no
//! artist twice on the page), and the new releases for them. For checking the suggestions.
use nekozame_tunes_core::{charts, foryou, tastes};
use std::collections::HashSet;

fn main() {
    let path = std::env::args().nth(1).expect("a tastes.json");
    let mut t: tastes::Tastes = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    tastes::fill_ids(&mut t);
    let picked = t.picked;
    let mut used: HashSet<String> = HashSet::new();
    let mut show = |title: &str, artists: &[String]| {
        let fresh: Vec<&String> = artists.iter().filter(|a| used.insert(foryou::same_name(a))).collect();
        if fresh.len() >= 4 {
            println!("{title}: {}", fresh.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));
        }
    };
    let shelves = foryou::shelves(&picked, 10);
    for s in shelves.iter().filter(|s| s.kind == foryou::Kind::Genre) {
        show(&s.title, &s.artists);
    }
    for s in foryou::because(&picked, 2) {
        show(&format!("because you like {}", s.title), &s.artists);
    }
    for s in shelves.iter().filter(|s| s.kind == foryou::Kind::Mood) {
        show(&format!("mood: {}", s.title), &s.artists);
    }
    let genres = foryou::your_genres(&picked, 4);
    println!("(your genres: {})", genres.join(", "));
    let fresh = charts::fresh(90);
    let mut skip = HashSet::new();
    for (days, title) in [(7, "new this week"), (30, "new this month"), (90, "new, last 3 months")] {
        let list = if days == 90 { fresh.clone() } else { charts::fresh(days) };
        let picks = charts::for_you(&list, &genres, &skip, 8);
        for r in &picks {
            skip.insert(r.artist.to_lowercase());
        }
        println!("{title}: {}", picks.iter().map(|r| format!("{} - {}", r.artist, r.title)).collect::<Vec<_>>().join("; "));
    }
}
