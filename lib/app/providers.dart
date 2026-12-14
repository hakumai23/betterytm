import 'dart:async';
import 'package:betterytm/platform/media_session.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

abstract class BetterYtmBackend {
  Stream<rust_api.PlaybackStateDto> subscribePlaybackState();
  Future<rust_api.PlaybackStateDto> getPlaybackState();
  Future<void> playTracks(List<rust_api.TrackDto> tracks, int startIndex);
  Future<void> play();
  Future<void> pause();
  Future<void> seekMs(int positionMs);
  Future<void> next();
  Future<void> previous();
  Future<void> setVolume(double volume);
  Future<void> setEq(bool enabled, List<double> bandsDb);
  Future<void> setCrossfade(double seconds);
  Future<void> setAutomix(bool enabled);
  Future<List<rust_api.AudioDeviceDto>> listAudioDevices();
  Future<void> setPreferredAudioDevice(String? deviceName);
  Future<List<rust_api.TrackDto>> getQueue();

  Future<List<rust_api.HomeSectionDto>> ytmHome();
  Future<rust_api.SearchResultDto> ytmSearch(String query);
  Future<List<rust_api.PlaylistSummaryDto>> ytmLibraryPlaylists();
  Future<List<rust_api.TrackDto>> ytmPlaylistTracks(String playlistId);
  Future<rust_api.StreamResolvedDto> resolveVideoStream(String videoId);

  Future<bool> isGoogleLoggedIn();
  Future<bool> setGoogleAuthCookies(String accountName, String cookieHeader);
  Future<void> logoutGoogleAccount();
  Future<void> submitWebviewPoToken(String binding, String poToken);
  Future<void> setExternalPotokenUrl(String? url);

  Future<rust_api.LyricsDocumentDto> fetchLyrics({
    required String videoId,
    required String title,
    required String artist,
    String? album,
    required int durationMs,
    String? forcedProviderId,
  });
  Future<rust_api.LyricsDocumentDto> translateLyrics({
    required rust_api.LyricsDocumentDto doc,
    required String targetLang,
    required String backendKind,
    String? apiKey,
    String? endpoint,
    String? model,
  });
  Future<List<rust_api.LyricsProviderDto>> listLyricsProviders();
  Future<void> saveLyricsProviders(List<rust_api.LyricsProviderDto> providers);

  Future<rust_api.DownloadDto> downloadTrack(rust_api.TrackDto track);
  Future<List<rust_api.DownloadDto>> listDownloads();
  Future<void> deleteDownload(String trackId);
  Future<List<rust_api.TrackDto>> scanLocalFolder(String folderPath);
  Future<List<rust_api.TrackDto>> searchLocalMusic(String query);
  Future<List<rust_api.WebDavEntryDto>> browseWebdav({
    required String baseUrl,
    String? username,
    String? password,
    required String relPath,
  });

  Future<rust_api.AddonModuleDto> addSourceModule(String baseUrl);
  Future<List<rust_api.AddonModuleDto>> listSourceModules();
  Future<void> toggleSourceModule(
      String id, bool enabled, String settingsValuesJson);
  Future<void> removeSourceModule(String id);

  Stream<rust_api.PartyStateDto> subscribePartyEvents();
  Future<rust_api.PartyStateDto> createListenParty(
      String serverUrl, String displayName, int maxMembers);
  Future<rust_api.PartyStateDto> joinListenParty(
      String serverUrl, String code, String displayName);
  Future<void> sendPartyControlJson(String payloadJson);
  Future<void> leaveListenParty();

  Future<String> importSpotify(String playlistUrl, String? oauthToken);
  Future<void> saveScrobbleSettings({
    required String lastfmApiKey,
    required String lastfmApiSecret,
    required String lastfmSessionKey,
    required String listenbrainzToken,
  });
  Future<void> triggerScrobbleCurrent();
  Future<void> setDiscordRpcEnabled(bool enabled);
  Future<List<Color>> extractArtworkPalette(String source);
}

class RustBetterYtmBackend implements BetterYtmBackend {
  @override
  Stream<rust_api.PlaybackStateDto> subscribePlaybackState() =>
      rust_api.subscribePlaybackState();

  @override
  Future<rust_api.PlaybackStateDto> getPlaybackState() =>
      rust_api.getPlaybackState();

  @override
  Future<void> playTracks(List<rust_api.TrackDto> tracks, int startIndex) =>
      rust_api.playTracks(tracks: tracks, startIndex: startIndex);

  @override
  Future<void> play() => rust_api.playbackPlay();

  @override
  Future<void> pause() => rust_api.playbackPause();

  @override
  Future<void> seekMs(int positionMs) =>
      rust_api.playbackSeek(positionMs: BigInt.from(positionMs));

  @override
  Future<void> next() => rust_api.playbackNext();

  @override
  Future<void> previous() => rust_api.playbackPrevious();

  @override
  Future<void> setVolume(double volume) => rust_api.setVolume(volume: volume);

  @override
  Future<void> setEq(bool enabled, List<double> bandsDb) =>
      rust_api.setEq(enabled: enabled, bandsDb: bandsDb);

  @override
  Future<void> setCrossfade(double seconds) =>
      rust_api.setCrossfade(seconds: seconds);

  @override
  Future<void> setAutomix(bool enabled) =>
      rust_api.setAutomixEnabled(enabled: enabled);

  @override
  Future<List<rust_api.AudioDeviceDto>> listAudioDevices() =>
      rust_api.listAudioDevices();

  @override
  Future<void> setPreferredAudioDevice(String? deviceName) =>
      rust_api.setPreferredAudioDevice(deviceName: deviceName);

  @override
  Future<List<rust_api.TrackDto>> getQueue() => rust_api.getQueue();

  @override
  Future<List<rust_api.HomeSectionDto>> ytmHome() => rust_api.ytmHome();

  @override
  Future<rust_api.SearchResultDto> ytmSearch(String query) =>
      rust_api.ytmSearch(query: query);

  @override
  Future<List<rust_api.PlaylistSummaryDto>> ytmLibraryPlaylists() =>
      rust_api.ytmLibraryPlaylists();

  @override
  Future<List<rust_api.TrackDto>> ytmPlaylistTracks(String playlistId) =>
      rust_api.ytmPlaylistTracks(playlistId: playlistId);

  @override
  Future<rust_api.StreamResolvedDto> resolveVideoStream(String videoId) =>
      rust_api.resolveVideoStream(videoId: videoId);

  @override
  Future<bool> isGoogleLoggedIn() => rust_api.isGoogleLoggedIn();

  @override
  Future<bool> setGoogleAuthCookies(String accountName, String cookieHeader) =>
      rust_api.setGoogleAuthCookies(
        accountName: accountName,
        cookieHeader: cookieHeader,
      );

  @override
  Future<void> logoutGoogleAccount() => rust_api.logoutGoogleAccount();

  @override
  Future<void> submitWebviewPoToken(String binding, String poToken) =>
      rust_api.submitWebviewPoToken(binding: binding, poToken: poToken);

  @override
  Future<void> setExternalPotokenUrl(String? url) =>
      rust_api.setExternalPotokenUrl(url: url);

  @override
  Future<rust_api.LyricsDocumentDto> fetchLyrics({
    required String videoId,
    required String title,
    required String artist,
    String? album,
    required int durationMs,
    String? forcedProviderId,
  }) =>
      rust_api.fetchLyrics(
        videoId: videoId,
        title: title,
        artist: artist,
        album: album,
        durationMs: BigInt.from(durationMs),
        forcedProviderId: forcedProviderId,
      );

  @override
  Future<rust_api.LyricsDocumentDto> translateLyrics({
    required rust_api.LyricsDocumentDto doc,
    required String targetLang,
    required String backendKind,
    String? apiKey,
    String? endpoint,
    String? model,
  }) =>
      rust_api.translateLyricsDoc(
        docDto: doc,
        targetLang: targetLang,
        backendKind: backendKind,
        apiKey: apiKey,
        endpoint: endpoint,
        model: model,
      );

  @override
  Future<List<rust_api.LyricsProviderDto>> listLyricsProviders() =>
      rust_api.listLyricsProviders();

  @override
  Future<void> saveLyricsProviders(
          List<rust_api.LyricsProviderDto> providers) =>
      rust_api.saveLyricsProviders(providers: providers);

  @override
  Future<rust_api.DownloadDto> downloadTrack(rust_api.TrackDto track) =>
      rust_api.downloadTrack(track: track);

  @override
  Future<List<rust_api.DownloadDto>> listDownloads() => rust_api.listDownloads();

  @override
  Future<void> deleteDownload(String trackId) =>
      rust_api.deleteDownload(trackId: trackId);

  @override
  Future<List<rust_api.TrackDto>> scanLocalFolder(String folderPath) =>
      rust_api.scanLocalMusicFolder(folderPath: folderPath);

  @override
  Future<List<rust_api.TrackDto>> searchLocalMusic(String query) =>
      rust_api.searchLocalMusic(query: query);

  @override
  Future<List<rust_api.WebDavEntryDto>> browseWebdav({
    required String baseUrl,
    String? username,
    String? password,
    required String relPath,
  }) =>
      rust_api.browseWebdav(
        baseUrl: baseUrl,
        username: username,
        password: password,
        relPath: relPath,
      );

  @override
  Future<rust_api.AddonModuleDto> addSourceModule(String baseUrl) =>
      rust_api.addSourceModule(baseUrl: baseUrl);

  @override
  Future<List<rust_api.AddonModuleDto>> listSourceModules() =>
      rust_api.listSourceModules();

  @override
  Future<void> toggleSourceModule(
          String id, bool enabled, String settingsValuesJson) =>
      rust_api.toggleSourceModule(
        id: id,
        enabled: enabled,
        settingsValuesJson: settingsValuesJson,
      );

  @override
  Future<void> removeSourceModule(String id) =>
      rust_api.removeSourceModule(id: id);

  @override
  Stream<rust_api.PartyStateDto> subscribePartyEvents() =>
      rust_api.subscribePartyEvents();

  @override
  Future<rust_api.PartyStateDto> createListenParty(
          String serverUrl, String displayName, int maxMembers) =>
      rust_api.createListenParty(
        serverUrl: serverUrl,
        displayName: displayName,
        maxMembers: maxMembers,
      );

  @override
  Future<rust_api.PartyStateDto> joinListenParty(
          String serverUrl, String code, String displayName) =>
      rust_api.joinListenParty(
        serverUrl: serverUrl,
        code: code,
        displayName: displayName,
      );

  @override
  Future<void> sendPartyControlJson(String payloadJson) =>
      rust_api.sendPartyControlJson(payloadJson: payloadJson);

  @override
  Future<void> leaveListenParty() => rust_api.leaveListenParty();

  @override
  Future<String> importSpotify(String playlistUrl, String? oauthToken) =>
      rust_api.importSpotify(playlistUrl: playlistUrl, oauthToken: oauthToken);

  @override
  Future<void> saveScrobbleSettings({
    required String lastfmApiKey,
    required String lastfmApiSecret,
    required String lastfmSessionKey,
    required String listenbrainzToken,
  }) =>
      rust_api.saveScrobbleSettings(
        lastfmApiKey: lastfmApiKey,
        lastfmApiSecret: lastfmApiSecret,
        lastfmSessionKey: lastfmSessionKey,
        listenbrainzToken: listenbrainzToken,
      );

  @override
  Future<void> triggerScrobbleCurrent() => rust_api.triggerScrobbleCurrent();

  @override
  Future<void> setDiscordRpcEnabled(bool enabled) =>
      rust_api.setDiscordRpcEnabled(enabled: enabled);

  @override
  Future<List<Color>> extractArtworkPalette(String source) async {
    final ints = await rust_api.extractArtworkPalette(source: source);
    return ints.map((argb) => Color(argb)).toList();
  }
}

final backendProvider = Provider<BetterYtmBackend>((ref) {
  return RustBetterYtmBackend();
});

final mediaSessionProvider = Provider<PlatformMediaSession>((ref) {
  final backend = ref.watch(backendProvider);
  final session = PlatformMediaSession(
    MediaSessionCallbacks(
      onPlay: () async {
        if (ref.read(mvModeProvider)) {
          await ref.read(videoAdapterProvider).play();
        } else {
          await backend.play();
        }
      },
      onPause: () async {
        if (ref.read(mvModeProvider)) {
          await ref.read(videoAdapterProvider).pause();
        } else {
          await backend.pause();
        }
      },
      onSeekMs: (ms) async {
        if (ref.read(mvModeProvider)) {
          await ref.read(videoAdapterProvider).seekMs(ms);
        } else {
          await backend.seekMs(ms);
        }
      },
      onNext: backend.next,
      onPrevious: backend.previous,
      onStop: () async {
        if (ref.read(mvModeProvider)) {
          await ref.read(videoAdapterProvider).pause();
        }
        await backend.pause();
      },
    ),
  );
  ref.onDispose(session.dispose);
  return session;
});

final playbackStateProvider =
    StreamProvider<rust_api.PlaybackStateDto>((ref) async* {
  final backend = ref.watch(backendProvider);
  final mediaSession = ref.watch(mediaSessionProvider);
  await mediaSession.init();

  await for (final snap in backend.subscribePlaybackState()) {
    final tr = snap.currentTrack;
    if (tr != null) {
      mediaSession.updateNowPlaying(
        id: tr.id,
        title: tr.title,
        artist: tr.artist,
        album: tr.album,
        artworkUrl: tr.artworkUrl,
        durationMs: snap.durationMs.toInt(),
        positionMs: snap.positionMs.toInt(),
        isPlaying: snap.isPlaying,
      );
    }
    yield snap;
  }
});

final artworkPaletteProvider = StateProvider<List<Color>>(
  (ref) => const [
    Color(0xFF7A1C3C),
    Color(0xFF282058),
    Color(0xFF143C54),
    Color(0xFF421C4A),
  ],
);

final lyricsStateProvider =
    StateProvider<AsyncValue<rust_api.LyricsDocumentDto?>>(
  (ref) => const AsyncValue.data(null),
);

final showTranslationProvider = StateProvider<bool>((ref) => false);

final translationSettingsProvider = StateProvider<
    ({
      String targetLang,
      String backendKind,
      String apiKey,
      String endpoint,
      String model,
    })>(
  (ref) => (
    targetLang: 'ja',
    backendKind: 'google',
    apiKey: '',
    endpoint: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
  ),
);

final mvModeProvider = StateProvider<bool>((ref) => false);
final videoAdapterProvider = Provider<VideoPlaybackAdapter>((ref) {
  final adapter = VideoPlaybackAdapter();
  ref.onDispose(adapter.dispose);
  return adapter;
});

class PartyController extends Notifier<rust_api.PartyStateDto?> {
  StreamSubscription<rust_api.PartyStateDto>? _sub;

  @override
  rust_api.PartyStateDto? build() {
    final backend = ref.watch(backendProvider);
    _sub?.cancel();
    _sub = backend.subscribePartyEvents().listen((event) {
      state = event;
    });
    ref.onDispose(() => _sub?.cancel());
    return null;
  }

  Future<rust_api.PartyStateDto> createParty(
      String serverUrl, String displayName, int maxMembers) async {
    final st = await ref
        .read(backendProvider)
        .createListenParty(serverUrl, displayName, maxMembers);
    state = st;
    return st;
  }

  Future<rust_api.PartyStateDto> joinParty(
      String serverUrl, String code, String displayName) async {
    final st = await ref
        .read(backendProvider)
        .joinListenParty(serverUrl, code, displayName);
    state = st;
    return st;
  }

  Future<void> leaveParty() async {
    await ref.read(backendProvider).leaveListenParty();
    state = null;
  }
}

final partyControllerProvider =
    NotifierProvider<PartyController, rust_api.PartyStateDto?>(
  PartyController.new,
);

final selectedNavIndexProvider = StateProvider<int>((ref) => 0);
final playerExpandedProvider = StateProvider<bool>((ref) => false);
final desktopRightDrawerOpenProvider = StateProvider<bool>((ref) => true);

class TrackSideEffectsCoordinator {
  TrackSideEffectsCoordinator(this.ref);
  final Ref ref;
  int _seq = 0;

  Future<void> syncTrack(rust_api.TrackDto? track) async {
    if (track == null) return;
    final seq = ++_seq;
    final backend = ref.read(backendProvider);
    ref.read(showTranslationProvider.notifier).state = false;

    if (track.artworkUrl != null && track.artworkUrl!.isNotEmpty) {
      unawaited(
        backend.extractArtworkPalette(track.artworkUrl!).then((palette) {
          if (seq == _seq && palette.length >= 4) {
            ref.read(artworkPaletteProvider.notifier).state = palette;
          }
        }).catchError((_) {}),
      );
    }

    ref.read(lyricsStateProvider.notifier).state = const AsyncValue.loading();
    try {
      final doc = await backend.fetchLyrics(
        videoId: track.id,
        title: track.title,
        artist: track.artist,
        album: track.album.isEmpty ? null : track.album,
        durationMs: track.durationMs.toInt(),
      );
      if (seq == _seq) {
        ref.read(lyricsStateProvider.notifier).state = AsyncValue.data(doc);
      }
    } catch (e, st) {
      if (seq == _seq) {
        ref.read(lyricsStateProvider.notifier).state = AsyncValue.error(e, st);
      }
    }
  }
}

final trackSideEffectsProvider = Provider<TrackSideEffectsCoordinator>((ref) {
  return TrackSideEffectsCoordinator(ref);
});

Future<void> toggleActivePlayPause(
    WidgetRef ref, rust_api.PlaybackStateDto? snap) async {
  final backend = ref.read(backendProvider);
  if (ref.read(mvModeProvider)) {
    final video = ref.read(videoAdapterProvider);
    if (video.isPlaying) {
      await video.pause();
    } else {
      await video.play();
    }
    return;
  }
  if (snap?.isPlaying == true) {
    await backend.pause();
  } else {
    await backend.play();
  }
}

Future<void> seekActiveMs(WidgetRef ref, int positionMs) async {
  final clamped = positionMs.clamp(0, 1 << 30);
  if (ref.read(mvModeProvider)) {
    await ref.read(videoAdapterProvider).seekMs(clamped);
  } else {
    await ref.read(backendProvider).seekMs(clamped);
  }
}

Future<void> setActiveVolume(WidgetRef ref, double volume) async {
  final v = volume.clamp(0.0, 1.0);
  if (ref.read(mvModeProvider)) {
    await ref.read(videoAdapterProvider).setVolume(v);
  }
  await ref.read(backendProvider).setVolume(v);
}

Future<void> exitMvModeIfActive(WidgetRef ref,
    {bool resumeAudio = false}) async {
  if (!ref.read(mvModeProvider)) return;
  final video = ref.read(videoAdapterProvider);
  final backend = ref.read(backendProvider);
  final pos = await video.pauseAndPositionMs();
  ref.read(mvModeProvider.notifier).state = false;
  if (resumeAudio) {
    if (pos > 0) {
      await backend.seekMs(pos);
    }
    await backend.play();
  }
}

int interpolatedPlayheadMs(rust_api.PlaybackStateDto snap) {
  final base = snap.positionMs.toInt();
  if (!snap.isPlaying) return base;
  final anchor = snap.anchorEpochMs;
  if (anchor <= 0) return base;
  final now = DateTime.now().millisecondsSinceEpoch;
  final delta = (now - anchor).clamp(0, 2000);
  final maxDur = snap.durationMs.toInt();
  final total = base + delta;
  return maxDur > 0 ? total.clamp(0, maxDur) : total;
}

String formatDurationMs(int ms) {
  final totalSec = (ms / 1000).floor().clamp(0, 999999);
  final m = totalSec ~/ 60;
  final s = totalSec % 60;
  return '$m:${s.toString().padLeft(2, '0')}';
}
