//! Plays this app puts together as a plain list of songs, for three things
//! Spotify does not offer other apps:
//!
//! - **Smart shuffle.** The playlist's songs in a random order, with a song
//!   Spotify suggests after every few of them. The order is this app's own,
//!   so it is played as a list, not as the playlist.
//! - **A playlist that ends at its end.** Soloist has no Autoplay switch: a
//!   playlist played as one runs on into recommended songs. A plain list has
//!   nothing to run on from, so with Autoplay off that is what Soloist gets.
//! - **An artist that goes on.** The popular songs are followed by those of
//!   the artist's releases, from the newest album on. Shuffle mixes only the
//!   popular ones.
//!
//! All need every song of the playlist or artist. What no page has loaded is
//! read over the playback session first, so the play waits a moment for the
//! answer (`Command::OwnList`, `Event::OwnList`).

use super::*;

/// Songs of the playlist between two suggested ones.
const SONGS_PER_SUGGESTION: usize = 3;

#[derive(Default)]
pub(super) struct OwnList {
    /// Smart shuffle is chosen. It only counts while shuffle is on and this
    /// computer plays; see `App::smart_shuffle_on`.
    pub(super) smart: bool,
    serial: u64,
    waiting: Option<Waiting>,
    order: Option<Order>,
    /// How `start_play` is to treat the request it is being handed.
    start: Option<Start>,
}

impl OwnList {
    /// Starts with the shuffle button's setting from the last run.
    pub(super) fn new(smart: bool) -> Self {
        Self {
            smart,
            ..Self::default()
        }
    }

    pub(super) fn cancel(&mut self) {
        self.waiting = None;
    }

    /// Shuffle coming on is the plain one until smart shuffle is chosen.
    pub(super) fn plain_shuffle(&mut self) {
        self.smart = false;
    }

    /// An order shuffled here is playing. Spotify reports it as a list with
    /// shuffle off, which is not the listener having turned shuffle off.
    pub(super) fn woven(&self) -> bool {
        self.order.is_some()
    }
}

/// A play held until its songs and suggestions arrive.
struct Waiting {
    serial: u64,
    at: Instant,
    request: PlayRequest,
    shuffle: bool,
    smart: bool,
    /// The songs, when the app already held all of them.
    songs: Option<Vec<String>>,
    /// Smart shuffle was turned on mid-song: the new order goes around the
    /// song playing, which keeps its place.
    around_playing: bool,
}

/// The shuffled order being played.
struct Order {
    songs: Vec<String>,
    suggested: HashSet<String>,
    /// The playlist or album its other songs come from.
    origin: Option<String>,
}

enum Start {
    /// As asked, with nothing put together.
    Plain,
    /// A list this module built out of `origin`.
    List {
        origin: Option<String>,
        in_order: bool,
    },
}

/// What `start_play` is to start.
pub(super) struct OwnPlay {
    pub(super) request: PlayRequest,
    /// What the interface shows as playing: the context a list was built
    /// from, or the request's own.
    pub(super) origin: Option<String>,
    /// The list is in its play order already and must not be shuffled.
    pub(super) in_order: bool,
}

impl OwnPlay {
    fn plain(request: PlayRequest) -> Self {
        Self {
            origin: request.context_uri.clone(),
            request,
            in_order: false,
        }
    }
}

impl App {
    /// The shuffle button is on smart shuffle, and it applies here.
    pub fn smart_shuffle_on(&self) -> bool {
        self.shuffle_wanted && self.own_list.smart && self.own_list_offered()
    }

    /// Another device plays only what the Web API can name, which an order
    /// of this app's own is not worth the risk of: it stays on this computer.
    fn own_list_offered(&self) -> bool {
        matches!(self.target(), Target::Local) || self.targets_own_soloist()
    }

    /// Whether playing `context` lists an artist's songs, which a chosen
    /// popular one starts too. Another device gets the popular ones alone.
    pub(super) fn lists_artist(&self, context: &str) -> bool {
        is_artist(context) && self.own_list_offered()
    }

    /// Whether smart shuffle added this song to the order playing now.
    pub fn is_suggestion(&self, uri: &str) -> bool {
        self.own_list
            .order
            .as_ref()
            .is_some_and(|order| order.suggested.contains(uri))
    }

    /// The shuffle button: off, shuffle, smart shuffle, and off again.
    pub(super) fn cycle_shuffle(&mut self) {
        let on = self
            .now_playing()
            .map_or(self.shuffle_wanted, |now| now.shuffle);
        if !on {
            self.own_list.smart = false;
            self.set_shuffle(true);
        } else if self.smart_shuffle_next() {
            self.start_smart_shuffle();
        } else {
            self.set_shuffle(false);
        }
    }

    /// With shuffle on, the shuffle button goes to smart shuffle next.
    pub fn smart_shuffle_next(&self) -> bool {
        self.own_list_offered() && !self.own_list.smart && !self.soloist_waiting()
    }

    pub(super) fn start_smart_shuffle(&mut self) {
        self.own_list.smart = true;
        self.session_dirty = true;
        self.weave_around_playing();
    }

    /// Shuffle is being turned off. Leaves smart shuffle with it, and goes
    /// back to the playlist's own order from the song playing. Returns
    /// whether it restarted playback, which then carries the new mode.
    pub(super) fn leave_smart_shuffle(&mut self) -> bool {
        self.own_list.smart = false;
        let Some(order) = self.own_list.order.take() else {
            return false;
        };
        let Some(origin) = order.origin else {
            return false;
        };
        let Some(now) = self
            .now_playing()
            .filter(|now| {
                now.playing
                    && order.songs.contains(&now.uri)
                    && !order.suggested.contains(&now.uri)
            })
        else {
            return false;
        };
        self.shuffle_wanted = false;
        self.shuffle_set_at = Some(Instant::now());
        self.session_dirty = true;
        let mut request = PlayRequest::context(origin).starting_at_uri(now.uri);
        request.position_ms = now.position_ms;
        self.start_play(request, false);
        true
    }

    /// Smart shuffle was chosen: the playlist playing now is put in a smart
    /// order around its current song. With none playing it applies to the
    /// next one started.
    fn weave_around_playing(&mut self) {
        if !self.now_playing().is_some_and(|now| now.playing) {
            return;
        }
        let Some(request) = self
            .playing_context_uri()
            .map(PlayRequest::context)
            .filter(can_weave)
        else {
            self.toast("Smart shuffle starts with the next playlist you play");
            return;
        };
        let songs = self.whole_list(&request);
        self.ask_for_list(request, true, true, songs, true);
    }

    /// Decides whether `request` plays as asked or as a list of this app's
    /// own. `None` means its songs are being read; `receive_own_list` starts
    /// it when they are here.
    pub(super) fn own_play(&mut self, request: PlayRequest, shuffle: bool) -> Option<OwnPlay> {
        match self.own_list.start.take() {
            Some(Start::Plain) => return Some(OwnPlay::plain(request)),
            Some(Start::List { origin, in_order }) => {
                return Some(OwnPlay {
                    request,
                    origin,
                    in_order,
                });
            }
            None => {}
        }
        self.own_list.waiting = None;
        self.own_list.order = None;
        let local = matches!(self.target(), Target::Local) && self.local.connected;
        if self.soloist_waiting() || !(self.targets_own_soloist() || local) {
            return Some(OwnPlay::plain(request));
        }
        let smart = shuffle && self.own_list.smart && can_weave(&request);
        let artist = plays_artist(&request);
        if !smart && !artist && !self.ends_with_its_songs(&request) {
            return Some(OwnPlay::plain(request));
        }
        let songs = self.whole_list(&request);
        if !smart
            && !artist
            && let Some(songs) = &songs
        {
            return Some(ending_list(request, songs, shuffle));
        }
        let mut keys: Vec<String> = request.context_uri.iter().cloned().collect();
        keys.extend(request.offset_uri.clone());
        self.set_play_pending(keys);
        self.ask_for_list(request, shuffle, smart, songs, false);
        None
    }

    /// Whether Soloist would run on from `request` into recommended songs
    /// although Autoplay is off. The built-in player follows the setting by
    /// itself.
    fn ends_with_its_songs(&self, request: &PlayRequest) -> bool {
        !self.settings.autoplay
            && self.targets_own_soloist()
            && request.context_uri.as_deref().is_some_and(has_songs)
    }

    fn ask_for_list(
        &mut self,
        request: PlayRequest,
        shuffle: bool,
        smart: bool,
        songs: Option<Vec<String>>,
        around_playing: bool,
    ) {
        self.own_list.serial = self.own_list.serial.wrapping_add(1);
        let seed = songs.as_deref().and_then(random_song);
        self.backend.send(Command::OwnList {
            serial: self.own_list.serial,
            context_uri: request.context_uri.clone(),
            read_songs: songs.is_none() || plays_artist(&request),
            suggest: smart,
            seed,
        });
        self.own_list.waiting = Some(Waiting {
            serial: self.own_list.serial,
            at: Instant::now(),
            request,
            shuffle,
            smart,
            songs,
            around_playing,
        });
    }

    /// The songs and suggestions a held play asked for. An answer for a play
    /// something newer replaced is dropped. Whatever is missing, the play
    /// still starts, as Spotify would play it.
    pub(super) fn receive_own_list(
        &mut self,
        serial: u64,
        songs: Option<Vec<String>>,
        following: Vec<String>,
        suggestions: Result<Vec<String>, String>,
    ) {
        if self
            .own_list
            .waiting
            .as_ref()
            .is_none_or(|waiting| waiting.serial != serial)
        {
            return;
        }
        let Some(waiting) = self.own_list.waiting.take() else {
            return;
        };
        let mut request = waiting.request;
        // Shuffle may have been switched off while this was on its way.
        let smart = waiting.smart && self.smart_shuffle_on();
        if waiting.around_playing && !smart {
            return;
        }
        let ends = self.ends_with_its_songs(&request);
        let artist = plays_artist(&request);
        let suggestions = if smart {
            let found = suggestions.unwrap_or_else(|error| {
                log::warn!("smart shuffle suggestions unavailable: {error}");
                Vec::new()
            });
            if found.is_empty() {
                self.toast("Smart shuffle: Spotify suggested nothing. Playing a plain shuffle");
            }
            found
        } else {
            Vec::new()
        };
        let songs = waiting.songs.or(songs).unwrap_or_default();
        let smart = !suggestions.is_empty();
        let nothing = songs.is_empty() && following.is_empty();
        if nothing || !(smart || ends || artist) {
            if !waiting.around_playing {
                self.start_own(Start::Plain, request);
            }
            return;
        }
        if !smart && waiting.around_playing {
            return;
        }
        if !smart && !artist {
            let shuffle = waiting.shuffle && self.shuffle_wanted;
            let play = ending_list(request, &songs, shuffle);
            let start = Start::List {
                origin: play.origin,
                in_order: play.in_order,
            };
            self.start_own(start, play.request);
            return;
        }
        if waiting.around_playing {
            let Some(now) = self.now_playing().filter(|now| now.playing) else {
                return;
            };
            request.offset_uri = Some(now.uri);
            request.offset_position = None;
            request.position_ms = now.position_ms;
        }
        // A sorted or filtered view plays its rows as a list and names its
        // playlist right after asking for the play.
        let origin = request.context_uri.clone().or_else(|| {
            self.assumed_context
                .as_ref()
                .filter(|assumed| assumed.at >= waiting.at && !assumed.uri.is_empty())
                .map(|assumed| assumed.uri.clone())
        });
        let first = match chosen(&request, &songs) {
            Some(index) => Some(songs[index].clone()),
            None => request.offset_uri.clone(),
        };
        let cap = if self.targets_own_soloist() {
            MAX_LIKED_URIS
        } else {
            MAX_PLAYED_URIS
        };
        let shuffle = smart || self.shuffle_wanted;
        let (mut order, suggested) = if shuffle {
            weave(first.clone(), &songs, suggestions, cap)
        } else {
            let songs = songs.into_iter().filter(|uri| is_listable(uri));
            (songs.collect(), HashSet::new())
        };
        // Few enough songs follow an artist's popular ones to need no cap.
        let own = order.len();
        for uri in following {
            if !order.contains(&uri) {
                order.push(uri);
            }
        }
        let start = first.map_or(0, |first| {
            let row = order.iter().position(|uri| *uri == first);
            row.unwrap_or_else(|| {
                order.insert(0, first);
                0
            })
        });
        if order.is_empty() {
            if !waiting.around_playing {
                self.start_own(Start::Plain, request);
            }
            return;
        }
        log::info!(
            "own list: {own} songs, {} of them suggested, and {} of an artist's releases",
            suggested.len(),
            order.len() - own
        );
        let mut list = PlayRequest::tracks(order.clone()).starting_at_index(start as u32);
        list.position_ms = request.position_ms;
        let start = Start::List {
            origin: origin.clone(),
            in_order: true,
        };
        self.start_own(start, list);
        self.own_list.order = shuffle.then_some(Order {
            songs: order,
            suggested,
            origin,
        });
    }

    /// Goes on with the shuffled order from `track`, after Soloist was
    /// started again in the middle of it and forgot it. `false` when no such
    /// order is playing.
    pub(super) fn resume_order(&mut self, track: &str, position_ms: u32) -> bool {
        if self.soloist_waiting() || !self.shuffle_wanted || !self.own_list_offered() {
            return false;
        }
        let Some(order) = self.own_list.order.take() else {
            return false;
        };
        let Some(index) = order.songs.iter().position(|uri| uri == track) else {
            return false;
        };
        let mut list = PlayRequest::tracks(order.songs.clone()).starting_at_index(index as u32);
        list.position_ms = position_ms;
        let start = Start::List {
            origin: order.origin.clone(),
            in_order: true,
        };
        self.start_own(start, list);
        self.own_list.order = Some(order);
        true
    }

    fn start_own(&mut self, start: Start, request: PlayRequest) {
        self.own_list.start = Some(start);
        self.start_play(request, false);
        // `start_play` may have returned before it looked.
        self.own_list.start = None;
    }

    /// Every song `request` covers, by row, with an empty entry for a row
    /// that cannot play. `None` while the app does not hold them all. Liked
    /// Songs answers with what has loaded, as every play of it does, and an
    /// artist with the popular songs.
    fn whole_list(&self, request: &PlayRequest) -> Option<Vec<String>> {
        fn whole<T>(list: &PagedList<T>) -> bool {
            list.base_offset == 0
                && list
                    .total
                    .is_some_and(|total| total as usize <= list.items.len())
        }
        fn track_uri(track: &Track) -> String {
            if track.is_playable == Some(false) {
                String::new()
            } else {
                track.uri.clone()
            }
        }
        let Some(context) = request.context_uri.as_deref() else {
            return Some(request.uris.clone());
        };
        let songs: Vec<String> = if context.ends_with(":collection") {
            let liked = &self.library.liked.items;
            liked.iter().map(|row| track_uri(&row.track)).collect()
        } else if let Some(id) = context.strip_prefix("spotify:artist:") {
            let popular = self.artist_pages.get(id)?.top_tracks.get()?;
            popular.iter().map(track_uri).collect()
        } else if let Some(id) = context.strip_prefix("spotify:playlist:") {
            let rows = &self.playlist_pages.get(id)?.items;
            if !whole(rows) {
                return None;
            }
            rows.items
                .iter()
                .map(|row| match row.playable() {
                    Some(PlayableItem::Track(track)) => track_uri(track),
                    Some(item) => item.uri().to_string(),
                    None => String::new(),
                })
                .collect()
        } else {
            let id = context.strip_prefix("spotify:album:")?;
            let tracks = &self.album_pages.get(id)?.tracks;
            if !whole(tracks) {
                return None;
            }
            tracks.items.iter().map(track_uri).collect()
        };
        (!songs.is_empty()).then_some(songs)
    }
}

/// A playlist or an album: a context with songs of its own and an end.
fn has_songs(context: &str) -> bool {
    context.starts_with("spotify:playlist:") || context.starts_with("spotify:album:")
}

fn is_artist(context: &str) -> bool {
    context.starts_with("spotify:artist:")
}

fn plays_artist(request: &PlayRequest) -> bool {
    request.context_uri.as_deref().is_some_and(is_artist)
}

fn can_weave(request: &PlayRequest) -> bool {
    match request.context_uri.as_deref() {
        Some(context) => {
            has_songs(context) || is_artist(context) || context.ends_with(":collection")
        }
        None => request.uris.len() > 1 && request.uris.iter().all(|uri| is_track(uri)),
    }
}

fn is_track(uri: &str) -> bool {
    uri.starts_with("spotify:track:")
}

/// What Spotify takes in a list: not a file on this computer, nor the empty
/// entry of a row that cannot play.
fn is_listable(uri: &str) -> bool {
    is_track(uri) || uri.starts_with("spotify:episode:")
}

fn random_song(songs: &[String]) -> Option<String> {
    let songs: Vec<&String> = songs.iter().filter(|uri| is_track(uri)).collect();
    (!songs.is_empty()).then(|| songs[rand::random_range(0..songs.len())].clone())
}

/// The row a play starts at, when it names one that is there and can play.
fn chosen(request: &PlayRequest, songs: &[String]) -> Option<usize> {
    let index = match (&request.offset_uri, request.offset_position) {
        (Some(uri), _) => songs.iter().position(|song| song == uri)?,
        (None, Some(position)) => position as usize,
        (None, None) => return None,
    };
    songs
        .get(index)
        .is_some_and(|uri| is_listable(uri))
        .then_some(index)
}

/// The play of a playlist as the list of its songs, which stops after the
/// last one. It goes as asked when the list would not start where asked.
fn ending_list(request: PlayRequest, songs: &[String], shuffle: bool) -> OwnPlay {
    let names_a_row = request.offset_uri.is_some() || request.offset_position.is_some();
    let start = chosen(&request, songs);
    if names_a_row && start.is_none() {
        return OwnPlay::plain(request);
    }
    let list: Vec<String> = songs
        .iter()
        .filter(|uri| is_listable(uri))
        .cloned()
        .collect();
    if list.is_empty() {
        return OwnPlay::plain(request);
    }
    // The chosen row's place once the rows that cannot be listed are out.
    let start = match start {
        Some(row) => songs[..row].iter().filter(|uri| is_listable(uri)).count(),
        None if shuffle => rand::random_range(0..list.len()),
        None => 0,
    };
    let mut play = if list.len() > MAX_LIKED_URIS {
        let first = list[start].clone();
        PlayRequest::tracks(cap_liked_uris(list, start, shuffle)).starting_at_uri(first)
    } else {
        PlayRequest::tracks(list).starting_at_index(start as u32)
    };
    play.position_ms = request.position_ms;
    OwnPlay {
        request: play,
        origin: request.context_uri,
        in_order: false,
    }
}

/// `songs` in a random order after `first`, with a suggestion after every
/// `SONGS_PER_SUGGESTION` of them, at most `cap` in all. A suggestion the
/// songs already hold is left out, so nothing plays twice because of it.
/// Once the suggestions run out the rest of the songs follow. Also returns
/// which songs of the order are suggestions.
fn weave(
    first: Option<String>,
    songs: &[String],
    suggestions: Vec<String>,
    cap: usize,
) -> (Vec<String>, HashSet<String>) {
    let mut rest: Vec<String> = songs
        .iter()
        .filter(|uri| is_listable(uri))
        .cloned()
        .collect();
    if let Some(first) = &first
        && let Some(index) = rest.iter().position(|uri| uri == first)
    {
        rest.remove(index);
    }
    for index in (1..rest.len()).rev() {
        rest.swap(index, rand::random_range(0..=index));
    }
    let mut seen: HashSet<String> = rest.iter().chain(&first).cloned().collect();
    let mut suggestions = suggestions
        .into_iter()
        .filter(|uri| is_track(uri) && seen.insert(uri.clone()));
    let mut order = Vec::new();
    let mut suggested = HashSet::new();
    for (index, uri) in first.into_iter().chain(rest).enumerate() {
        order.push(uri);
        if (index + 1) % SONGS_PER_SUGGESTION == 0
            && let Some(uri) = suggestions.next()
        {
            suggested.insert(uri.clone());
            order.push(uri);
        }
        if order.len() >= cap {
            break;
        }
    }
    order.truncate(cap);
    suggested.retain(|uri| order.contains(uri));
    (order, suggested)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs(prefix: &str, count: usize) -> Vec<String> {
        (1..=count)
            .map(|n| format!("spotify:track:{prefix}{n}"))
            .collect()
    }

    #[test]
    fn a_suggestion_follows_every_three_songs_and_the_chosen_song_leads() {
        let own = songs("p", 9);
        let (order, suggested) = weave(Some(own[4].clone()), &own, songs("r", 5), 1500);
        assert_eq!(order.len(), 12);
        assert_eq!(order[0], own[4]);
        for (index, uri) in order.iter().enumerate() {
            assert_eq!(suggested.contains(uri), index % 4 == 3, "row {index}");
        }
        let played: HashSet<&String> = order.iter().collect();
        assert_eq!(played.len(), order.len(), "nothing plays twice");
        assert!(own.iter().all(|uri| played.contains(uri)));
    }

    #[test]
    fn a_suggestion_the_playlist_holds_is_left_out() {
        let own = songs("p", 3);
        let picks = vec![own[1].clone(), "spotify:track:new".to_string()];
        let (order, suggested) = weave(None, &own, picks, 1500);
        assert_eq!(order.last().map(String::as_str), Some("spotify:track:new"));
        assert_eq!(order.len(), 4);
        assert_eq!(suggested.len(), 1);
    }

    #[test]
    fn the_songs_go_on_after_the_suggestions_and_stop_at_the_cap() {
        let own = songs("p", 20);
        let (order, _) = weave(None, &own, songs("r", 1), 1500);
        assert_eq!(order.len(), 21);
        let (order, suggested) = weave(None, &own, songs("r", 20), 7);
        assert_eq!(order.len(), 7);
        assert_eq!(suggested.len(), 1);
    }

    #[test]
    fn an_ending_list_starts_on_the_chosen_row_without_the_unplayable_ones() {
        let mut own = songs("p", 5);
        own[1] = String::new();
        own[2] = "spotify:local:a:b:c:1".into();
        let request = PlayRequest::context("spotify:playlist:x").starting_at_uri(&own[3]);
        let play = ending_list(request, &own, false);
        assert_eq!(play.origin.as_deref(), Some("spotify:playlist:x"));
        assert_eq!(play.request.context_uri, None);
        assert_eq!(play.request.uris.len(), 3);
        assert_eq!(play.request.offset_position, Some(1));
        assert_eq!(play.request.uris[1], own[3]);

        // A song the rows do not show goes as asked.
        let request =
            PlayRequest::context("spotify:playlist:x").starting_at_uri("spotify:track:gone");
        let play = ending_list(request.clone(), &own, false);
        assert_eq!(play.request, request);
    }

    #[test]
    fn a_long_ending_list_keeps_the_chosen_song() {
        let own = songs("p", MAX_LIKED_URIS + 200);
        let picked = own[MAX_LIKED_URIS + 100].clone();
        let request = PlayRequest::context("spotify:playlist:x").starting_at_uri(&picked);
        let play = ending_list(request, &own, false);
        assert_eq!(play.request.uris.len(), MAX_LIKED_URIS);
        assert!(play.request.uris.contains(&picked));
        assert_eq!(play.request.offset_uri, Some(picked));
    }
}
