import 'dart:async';
import 'dart:typed_data';
import 'package:betterytm/app/providers.dart';
import 'package:betterytm/app/shell.dart';
import 'package:betterytm/features/library/library_screen.dart';
import 'package:betterytm/features/party/party_screen.dart';
import 'package:betterytm/features/player/player_sheet.dart';
import 'package:betterytm/features/settings/settings_screen.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

class FakeBetterYtmBackend implements BetterYtmBackend {
  final _playbackController =
      StreamController<rust_api.PlaybackStateDto>.broadcast();
  final _partyController =
      StreamController<rust_api.PartyStateDto>.broadcast();

  static final demoTrack = rust_api.TrackDto(
    id: 'dQw4w9WgXcQ',
    title: 'Sample Hi-Res Anthem',
    artist: 'Test Artist',
    album: 'BetterYTM Sessions',
    durationMs: BigInt.from(210000),
    artworkUrl: null,
    sourceUri: null,
    sourceBadge: 'YTM',
  );

  rust_api.PlaybackStateDto _state = rust_api.PlaybackStateDto(
    isPlaying: false,
    isBuffering: false,
    currentTrack: demoTrack,
    currentIndex: 0,
    queueLen: 1,
    positionMs: BigInt.from(1500),
    durationMs: BigInt.from(210000),
    anchorEpochMs: 0,
    volume: 0.85,
    repeatMode: 'off',
    shuffle: false,
    eqEnabled: false,
    eqBandsDb: Float32List(10),
    crossfadeSeconds: 4.0,
    automixEnabled: true,
    spectrumBands: Float32List.fromList(List<double>.filled(16, 0.3)),
    activeDevice: 'Default Output',
    errorMessage: null,
  );

  List<rust_api.LyricsProviderDto> _providers = [
    const rust_api.LyricsProviderDto(
      id: 'bini',
      displayName: 'BiniLyrics (Apple Music)',
      enabled: true,
      priority: 0,
      customBaseUrl: null,
    ),
    const rust_api.LyricsProviderDto(
      id: 'lrclib',
      displayName: 'LRCLIB',
      enabled: true,
      priority: 1,
      customBaseUrl: null,
    ),
  ];

  List<rust_api.AddonModuleDto> _modules = [
    const rust_api.AddonModuleDto(
      id: 'lossless-demo',
      name: 'Demo Lossless Source',
      baseUrl: 'https://addon.local',
      version: '1.2.0',
      description: 'Test BitChord addon module',
      enabled: true,
      priority: 0,
      checkValidLossless: true,
      settingsSchemaJson: '[]',
      settingsValuesJson: '{}',
    ),
  ];

  bool lastEqEnabled = false;
  bool lastTranslated = false;
  bool lastDiscordEnabled = true;
  int playCalls = 0;
  bool failPlaylists = false;
  List<rust_api.DownloadDto> downloads = const [];
  List<rust_api.TrackDto> localTracks = const [];

  void dispose() {
    _playbackController.close();
    _partyController.close();
  }

  void _emitState(rust_api.PlaybackStateDto next) {
    _state = next;
    _playbackController.add(next);
  }

  @override
  Stream<rust_api.PlaybackStateDto> subscribePlaybackState() async* {
    yield _state;
    yield* _playbackController.stream;
  }

  @override
  Future<rust_api.PlaybackStateDto> getPlaybackState() async => _state;

  @override
  Future<void> playTracks(List<rust_api.TrackDto> tracks, int startIndex) async {
    final tr = tracks[startIndex];
    _emitState(
      rust_api.PlaybackStateDto(
        isPlaying: true,
        isBuffering: false,
        currentTrack: tr,
        currentIndex: startIndex,
        queueLen: tracks.length,
        positionMs: BigInt.zero,
        durationMs: tr.durationMs,
        anchorEpochMs: DateTime.now().millisecondsSinceEpoch,
        volume: _state.volume,
        repeatMode: _state.repeatMode,
        shuffle: _state.shuffle,
        eqEnabled: _state.eqEnabled,
        eqBandsDb: _state.eqBandsDb,
        crossfadeSeconds: _state.crossfadeSeconds,
        automixEnabled: _state.automixEnabled,
        spectrumBands: _state.spectrumBands,
        activeDevice: _state.activeDevice,
        errorMessage: null,
      ),
    );
  }

  @override
  Future<void> play() async {
    playCalls++;
    _emitState(
      rust_api.PlaybackStateDto(
        isPlaying: true,
        isBuffering: false,
        currentTrack: _state.currentTrack,
        currentIndex: _state.currentIndex,
        queueLen: _state.queueLen,
        positionMs: _state.positionMs,
        durationMs: _state.durationMs,
        anchorEpochMs: DateTime.now().millisecondsSinceEpoch,
        volume: _state.volume,
        repeatMode: _state.repeatMode,
        shuffle: _state.shuffle,
        eqEnabled: _state.eqEnabled,
        eqBandsDb: _state.eqBandsDb,
        crossfadeSeconds: _state.crossfadeSeconds,
        automixEnabled: _state.automixEnabled,
        spectrumBands: _state.spectrumBands,
        activeDevice: _state.activeDevice,
        errorMessage: null,
      ),
    );
  }

  @override
  Future<void> pause() async {
    playCalls++;
    _emitState(
      rust_api.PlaybackStateDto(
        isPlaying: false,
        isBuffering: false,
        currentTrack: _state.currentTrack,
        currentIndex: _state.currentIndex,
        queueLen: _state.queueLen,
        positionMs: _state.positionMs,
        durationMs: _state.durationMs,
        anchorEpochMs: DateTime.now().millisecondsSinceEpoch,
        volume: _state.volume,
        repeatMode: _state.repeatMode,
        shuffle: _state.shuffle,
        eqEnabled: _state.eqEnabled,
        eqBandsDb: _state.eqBandsDb,
        crossfadeSeconds: _state.crossfadeSeconds,
        automixEnabled: _state.automixEnabled,
        spectrumBands: _state.spectrumBands,
        activeDevice: _state.activeDevice,
        errorMessage: null,
      ),
    );
  }

  @override
  Future<void> seekMs(int positionMs) async {}

  @override
  Future<void> next() async {}

  @override
  Future<void> previous() async {}

  @override
  Future<void> setVolume(double volume) async {}

  @override
  Future<void> setEq(bool enabled, List<double> bandsDb) async {
    lastEqEnabled = enabled;
  }

  @override
  Future<void> setCrossfade(double seconds) async {}

  @override
  Future<void> setAutomix(bool enabled) async {}

  @override
  Future<List<rust_api.AudioDeviceDto>> listAudioDevices() async => const [
        rust_api.AudioDeviceDto(
          name: 'Default Output',
          isDefault: true,
          sampleRate: 48000,
        ),
      ];

  @override
  Future<void> setPreferredAudioDevice(String? deviceName) async {}

  @override
  Future<List<rust_api.TrackDto>> getQueue() async => [demoTrack];

  @override
  Future<List<rust_api.HomeSectionDto>> ytmHome() async => [
        rust_api.HomeSectionDto(
          title: 'Quick Picks',
          items: [demoTrack],
        ),
      ];

  @override
  Future<rust_api.SearchResultDto> ytmSearch(String query) async =>
      rust_api.SearchResultDto(songs: [demoTrack], playlists: const []);

  @override
  Future<List<rust_api.PlaylistSummaryDto>> ytmLibraryPlaylists() async {
    if (failPlaylists) {
      throw Exception('Offline error');
    }
    return const [];
  }

  @override
  Future<List<rust_api.TrackDto>> ytmPlaylistTracks(String playlistId) async =>
      [demoTrack];

  @override
  Future<rust_api.StreamResolvedDto> resolveVideoStream(String videoId) async =>
      const rust_api.StreamResolvedDto(
        url: 'https://example.invalid/video.mp4',
        mimeType: 'video/mp4',
        counterpartId: null,
        headers: [],
      );

  @override
  Future<bool> isGoogleLoggedIn() async => false;

  @override
  Future<bool> setGoogleAuthCookies(
          String accountName, String cookieHeader) async =>
      cookieHeader.contains('SAPISID');

  @override
  Future<void> logoutGoogleAccount() async {}

  @override
  Future<void> submitWebviewPoToken(String binding, String poToken) async {}

  @override
  Future<void> setExternalPotokenUrl(String? url) async {}

  @override
  Future<rust_api.LyricsDocumentDto> fetchLyrics({
    required String videoId,
    required String title,
    required String artist,
    String? album,
    required int durationMs,
    String? forcedProviderId,
  }) async {
    return rust_api.LyricsDocumentDto(
      trackKey: videoId,
      providerId: 'bini',
      providerName: 'BiniLyrics',
      granularity: 'word',
      lines: [
        rust_api.LyricLineDto(
          id: 0,
          startMs: BigInt.from(1000),
          endMs: BigInt.from(4000),
          text: 'Hello BetterYTM',
          spans: [
            rust_api.LyricSpanDto(
              text: 'Hello ',
              startMs: BigInt.from(1000),
              endMs: BigInt.from(2000),
              isWordStart: true,
              isBackground: false,
            ),
            rust_api.LyricSpanDto(
              text: 'BetterYTM',
              startMs: BigInt.from(2000),
              endMs: BigInt.from(4000),
              isWordStart: true,
              isBackground: false,
            ),
          ],
          backgroundText: null,
          backgroundTranslation: null,
          alignment: 'start',
          transliteration: null,
          translation: null,
          isInstrumental: false,
        ),
      ],
    );
  }

  @override
  Future<rust_api.LyricsDocumentDto> translateLyrics({
    required rust_api.LyricsDocumentDto doc,
    required String targetLang,
    required String backendKind,
    String? apiKey,
    String? endpoint,
    String? model,
  }) async {
    lastTranslated = true;
    return rust_api.LyricsDocumentDto(
      trackKey: doc.trackKey,
      providerId: doc.providerId,
      providerName: doc.providerName,
      granularity: doc.granularity,
      lines: [
        for (final l in doc.lines)
          rust_api.LyricLineDto(
            id: l.id,
            startMs: l.startMs,
            endMs: l.endMs,
            text: l.text,
            spans: l.spans,
            backgroundText: l.backgroundText,
            backgroundTranslation: l.backgroundTranslation,
            alignment: l.alignment,
            transliteration: l.transliteration,
            translation: 'こんにちは BetterYTM',
            isInstrumental: l.isInstrumental,
          ),
      ],
    );
  }

  @override
  Future<List<rust_api.LyricsProviderDto>> listLyricsProviders() async =>
      _providers;

  @override
  Future<void> saveLyricsProviders(
      List<rust_api.LyricsProviderDto> providers) async {
    _providers = providers;
  }

  @override
  Future<rust_api.DownloadDto> downloadTrack(rust_api.TrackDto track) async =>
      rust_api.DownloadDto(
        trackId: track.id,
        title: track.title,
        artist: track.artist,
        album: track.album,
        artworkUrl: null,
        filePath: '/tmp/${track.id}.opus',
        format: 'opus',
        status: 'complete',
        sizeBytes: 1024,
      );

  @override
  Future<List<rust_api.DownloadDto>> listDownloads() async => downloads;

  @override
  Future<void> deleteDownload(String trackId) async {}

  @override
  Future<List<rust_api.TrackDto>> scanLocalFolder(String folderPath) async =>
      localTracks;

  @override
  Future<List<rust_api.TrackDto>> searchLocalMusic(String query) async =>
      localTracks;

  @override
  Future<List<rust_api.WebDavEntryDto>> browseWebdav({
    required String baseUrl,
    String? username,
    String? password,
    required String relPath,
  }) async =>
      const [];

  @override
  Future<rust_api.AddonModuleDto> addSourceModule(String baseUrl) async =>
      _modules.first;

  @override
  Future<List<rust_api.AddonModuleDto>> listSourceModules() async => _modules;

  @override
  Future<void> toggleSourceModule(
      String id, bool enabled, String settingsValuesJson) async {
    _modules = [
      for (final m in _modules)
        if (m.id == id)
          rust_api.AddonModuleDto(
            id: m.id,
            name: m.name,
            baseUrl: m.baseUrl,
            version: m.version,
            description: m.description,
            enabled: enabled,
            priority: m.priority,
            checkValidLossless: m.checkValidLossless,
            settingsSchemaJson: m.settingsSchemaJson,
            settingsValuesJson: settingsValuesJson,
          )
        else
          m,
    ];
  }

  @override
  Future<void> removeSourceModule(String id) async {
    _modules = _modules.where((m) => m.id != id).toList();
  }

  @override
  Stream<rust_api.PartyStateDto> subscribePartyEvents() =>
      _partyController.stream;

  @override
  Future<rust_api.PartyStateDto> createListenParty(
      String serverUrl, String displayName, int maxMembers) async {
    final st = rust_api.PartyStateDto(
      connected: true,
      serverUrl: serverUrl,
      code: 'ABC789',
      memberId: 'host-1',
      clockOffsetMs: 12,
      hostOnlyControl: true,
      maxMembers: maxMembers,
      isPlaying: true,
      targetPlayheadMs: BigInt.from(3000),
      currentTrack: demoTrack,
      members: [
        rust_api.PartyMemberDto(
          memberId: 'host-1',
          displayName: displayName,
          isHost: true,
          connected: true,
        ),
      ],
      lastActivity: '$displayName created room ABC789',
    );
    _partyController.add(st);
    return st;
  }

  @override
  Future<rust_api.PartyStateDto> joinListenParty(
          String serverUrl, String code, String displayName) async =>
      createListenParty(serverUrl, displayName, 5);

  @override
  Future<void> sendPartyControlJson(String payloadJson) async {}

  @override
  Future<void> leaveListenParty() async {}

  @override
  Future<String> importSpotify(String playlistUrl, String? oauthToken) async =>
      'Imported 10 tracks';

  @override
  Future<void> saveScrobbleSettings({
    required String lastfmApiKey,
    required String lastfmApiSecret,
    required String lastfmSessionKey,
    required String listenbrainzToken,
  }) async {}

  @override
  Future<void> triggerScrobbleCurrent() async {}

  @override
  Future<void> setDiscordRpcEnabled(bool enabled) async {
    lastDiscordEnabled = enabled;
  }

  @override
  Future<List<Color>> extractArtworkPalette(String source) async => const [
        Color(0xFF7A1C3C),
        Color(0xFF282058),
        Color(0xFF143C54),
        Color(0xFF421C4A),
      ];
}

Widget _wrapTestApp(FakeBetterYtmBackend fake, Widget child) {
  return ProviderScope(
    overrides: [
      backendProvider.overrideWithValue(fake),
    ],
    child: MaterialApp(
      theme: ThemeData(brightness: Brightness.dark, useMaterial3: true),
      home: child,
    ),
  );
}

void main() {
  testWidgets('Mobile viewport renders NavigationBar and MiniPlayerBar',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(430, 900));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(_wrapTestApp(fake, const BetterYtmAppShell()));
    await tester.pumpAndSettle();

    expect(find.byType(NavigationBar), findsOneWidget);
    expect(find.byType(MiniPlayerBar), findsOneWidget);
    expect(find.text('Quick Picks'), findsOneWidget);
    expect(find.text('Sample Hi-Res Anthem'), findsWidgets);
  });

  testWidgets('Desktop viewport renders sidebar, right lyrics drawer, and translates lyrics',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(1280, 800));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(_wrapTestApp(fake, const BetterYtmAppShell()));
    await tester.pumpAndSettle();

    expect(find.byType(NavigationBar), findsNothing);
    expect(find.text('Lyrics & Queue'), findsOneWidget);
    expect(find.text('BiniLyrics'), findsOneWidget);
    expect(find.text('Hello '), findsOneWidget);
    expect(find.text('BetterYTM'), findsNWidgets(2));

    await tester.tap(find.byTooltip('Translate Lyrics'));
    await tester.pumpAndSettle();

    expect(fake.lastTranslated, isTrue);
    expect(find.text('こんにちは BetterYTM'), findsOneWidget);
  });

  testWidgets('FullPlayerView opens EQ sheet and enables 10-band EQ',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(1280, 800));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(_wrapTestApp(fake, const BetterYtmAppShell()));
    await tester.pumpAndSettle();

    await tester.tap(find.byType(MiniPlayerBar));
    await tester.pumpAndSettle();

    expect(find.byType(FullPlayerView), findsOneWidget);
    expect(find.text('Song'), findsOneWidget);
    expect(find.text('Video'), findsOneWidget);

    await tester.tap(find.byTooltip('EQ & Automix'));
    await tester.pumpAndSettle();

    expect(find.text('Audio Engine & 10-Band EQ'), findsOneWidget);
    await tester.tap(find.text('Bass Boost'));
    await tester.pumpAndSettle();

    expect(fake.lastEqEnabled, isTrue);
  });

  testWidgets('PartyScreen creates room and renders participants',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(900, 800));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(
      _wrapTestApp(fake, const Scaffold(body: PartyScreen())),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Create Party'));
    await tester.pumpAndSettle();

    expect(find.text('Room ABC789'), findsOneWidget);
    expect(find.text('Participants (1/5)'), findsOneWidget);
  });

  testWidgets('SettingsScreen loads lyrics providers and source modules',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(900, 900));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(
      _wrapTestApp(fake, const Scaffold(body: SettingsScreen())),
    );
    await tester.pumpAndSettle();

    expect(find.text('BiniLyrics (Apple Music)'), findsOneWidget);
    expect(find.text('Demo Lossless Source v1.2.0'), findsOneWidget);
  });

  testWidgets('Spacebar in Search TextField does not toggle playback',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(1280, 800));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(_wrapTestApp(fake, const BetterYtmAppShell()));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Search'));
    await tester.pumpAndSettle();

    final searchField = find.byType(TextField).first;
    await tester.tap(searchField);
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.enterText(searchField, 'hello world');
    await tester.pumpAndSettle();

    expect(fake.playCalls, 0);
  });

  testWidgets('SettingsScreen AI translation endpoint and model persist',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(900, 900));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(
      _wrapTestApp(fake, const Scaffold(body: SettingsScreen())),
    );
    await tester.pumpAndSettle();

    await tester.scrollUntilVisible(
      find.text('Google Translate'),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('Google Translate'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('OpenAI-Compatible').last);
    await tester.pumpAndSettle();

    final endpointField = find.widgetWithText(TextField, 'API Endpoint');
    final modelField = find.widgetWithText(TextField, 'Model Name');
    final keyField = find.widgetWithText(TextField, 'API Key');
    await tester.enterText(endpointField, 'https://custom.llm.local/v1');
    await tester.enterText(modelField, 'gpt-4.1-mini');
    await tester.enterText(keyField, 'test-placeholder-key');
    await tester.pumpAndSettle();

    final container = ProviderScope.containerOf(
      tester.element(find.byType(SettingsScreen)),
    );
    final cfg = container.read(translationSettingsProvider);
    expect(cfg.backendKind, 'openai');
    expect(cfg.endpoint, 'https://custom.llm.local/v1');
    expect(cfg.model, 'gpt-4.1-mini');
    expect(cfg.apiKey, 'test-placeholder-key');
  });

  testWidgets('LibraryScreen displays downloads and local music when offline',
      (tester) async {
    final fake = FakeBetterYtmBackend()
      ..failPlaylists = true
      ..downloads = [
        const rust_api.DownloadDto(
          trackId: 'dl-1',
          title: 'Offline Song',
          artist: 'Local Artist',
          album: 'Saved Album',
          artworkUrl: null,
          filePath: '/tmp/dl-1.webm',
          format: 'webm',
          status: 'completed',
          sizeBytes: 2048,
        ),
      ]
      ..localTracks = [
        rust_api.TrackDto(
          id: 'loc-1',
          title: 'FLAC Master',
          artist: 'Studio Band',
          album: 'HiRes',
          durationMs: BigInt.from(180000),
          artworkUrl: null,
          sourceUri: '/music/master.flac',
          sourceBadge: 'Local',
        ),
      ];
    await tester.binding.setSurfaceSize(const Size(900, 800));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(
      _wrapTestApp(fake, const Scaffold(body: LibraryScreen())),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Downloads'));
    await tester.pumpAndSettle();
    expect(find.text('Offline Song'), findsOneWidget);

    await tester.tap(find.text('Local Music'));
    await tester.pumpAndSettle();
    expect(find.text('FLAC Master'), findsOneWidget);
  });

  testWidgets('PartyScreen leaves room cleanly and recreates without shadow',
      (tester) async {
    final fake = FakeBetterYtmBackend();
    await tester.binding.setSurfaceSize(const Size(900, 800));
    addTearDown(() {
      fake.dispose();
      return tester.binding.setSurfaceSize(null);
    });

    await tester.pumpWidget(
      _wrapTestApp(fake, const Scaffold(body: PartyScreen())),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Create Party'));
    await tester.pumpAndSettle();
    expect(find.text('Room ABC789'), findsOneWidget);

    await tester.tap(find.text('Leave Party'));
    await tester.pumpAndSettle();
    expect(find.text('Create Party'), findsOneWidget);

    await tester.tap(find.text('Create Party'));
    await tester.pumpAndSettle();
    expect(find.text('Room ABC789'), findsOneWidget);
  });
}
