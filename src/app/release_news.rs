//! The releases Home announces, "New release from …": the newest ones by the
//! artists the listener plays often, followed or not. The New releases shelf
//! below knows only followed artists.

use std::collections::BTreeSet;

use super::*;
use crate::new_releases::ArtistRelease;

/// How long an answer about the same artists stands.
const ASK_AGAIN: Duration = Duration::from_secs(60 * 60);

impl App {
    fn often_played(&self) -> Vec<ArtistRef> {
        crate::new_releases::often_played(
            self.home
                .top_artists
                .get()
                .map(Vec::as_slice)
                .unwrap_or_default(),
            self.home
                .recently_played
                .get()
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )
    }

    /// Asks what the often played artists released last, once both lists
    /// they come from are here. Only the playback session can answer.
    pub(super) fn load_artist_releases(&mut self) {
        if !self.local_ready
            || self.home.artist_releases_loading
            || self.home.top_artists.is_loading()
            || self.home.recently_played.is_loading()
        {
            return;
        }
        let artists = self.often_played();
        let uris: BTreeSet<String> = artists
            .iter()
            .filter_map(|artist| artist.uri.clone())
            .collect();
        let known = self
            .home
            .artist_releases_asked
            .as_ref()
            .is_some_and(|(at, asked)| at.elapsed() < ASK_AGAIN && uris.is_subset(asked));
        if uris.is_empty() || known {
            return;
        }
        self.home.artist_releases_asked = Some((Instant::now(), uris));
        self.home.artist_releases_loading = true;
        self.home.artist_releases_generation += 1;
        self.backend.api(ApiRequest::ArtistReleases {
            artists,
            generation: self.home.artist_releases_generation,
        });
    }

    pub(super) fn receive_artist_releases(
        &mut self,
        generation: u64,
        result: crate::backend::ApiResult<Vec<ArtistRelease>>,
    ) {
        if generation != self.home.artist_releases_generation {
            return;
        }
        self.home.artist_releases_loading = false;
        match result {
            Ok(releases) => {
                self.home.artist_releases = releases;
                self.refresh_release_news();
                self.store_home_cache();
                // The lists may have named more artists in the meantime.
                self.load_artist_releases();
            }
            Err(error) => {
                log::warn!("releases of often played artists unavailable: {error}");
                self.home.artist_releases_asked = None;
            }
        }
    }

    /// Works out again what Home announces. The feed of followed artists
    /// counts too, so there is news before, or without, the session's answer.
    pub(super) fn refresh_release_news(&mut self) {
        let often = self.often_played();
        let mut found = self.home.artist_releases.clone();
        for album in self.home.new_releases.get().into_iter().flatten() {
            let Some(artist) = often
                .iter()
                .find(|artist| album.artists.iter().any(|by| by.uri == artist.uri))
            else {
                continue;
            };
            let portrait = self
                .home
                .top_artists
                .get()
                .into_iter()
                .flatten()
                .find(|top| Some(&top.uri) == artist.uri.as_ref())
                .map(|top| top.images.clone())
                .unwrap_or_default();
            found.push(ArtistRelease {
                artist: artist.clone(),
                portrait,
                album: album.clone(),
            });
        }
        let today = jiff::ZonedDateTime::now().date();
        self.home.release_news = crate::new_releases::news(found, today);
        let albums = self.home.release_news.iter();
        let albums = albums.map(|news| news.album.uri.clone()).collect();
        self.request_contains(albums);
    }
}
