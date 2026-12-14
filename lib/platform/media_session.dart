import 'dart:async';
import 'dart:io';
import 'package:audio_service/audio_service.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:webview_flutter/webview_flutter.dart';

class MediaSessionCallbacks {
  const MediaSessionCallbacks({
    required this.onPlay,
    required this.onPause,
    required this.onSeekMs,
    required this.onNext,
    required this.onPrevious,
    required this.onStop,
  });

  final Future<void> Function() onPlay;
  final Future<void> Function() onPause;
  final Future<void> Function(int positionMs) onSeekMs;
  final Future<void> Function() onNext;
  final Future<void> Function() onPrevious;
  final Future<void> Function() onStop;
}

/// Manages OS media session integration:
/// - On iOS: `audio_service` (`MPNowPlayingInfoCenter`) + `AudioBridge.swift` (`AVAudioSession`)
/// - On Linux: Rust `zbus` MPRIS2 runs natively in `betterytm_core`
class PlatformMediaSession {
  PlatformMediaSession(this.callbacks);

  final MediaSessionCallbacks callbacks;
  static const _iosAudioChannel = MethodChannel('com.betterytm/ios_audio');
  _BetterYtmAudioHandler? _iosHandler;
  bool _initialized = false;
  String? _lastMediaKey;
  bool? _lastIsPlaying;
  int _lastPositionMs = -1;

  Future<void> init() async {
    if (_initialized) return;
    _initialized = true;
    if (!kIsWeb && Platform.isIOS) {
      try {
        _iosAudioChannel.setMethodCallHandler((call) async {
          switch (call.method) {
            case 'onOldDeviceUnavailable':
            case 'onInterruptionBegan':
              await callbacks.onPause();
              break;
            case 'onInterruptionEnded':
              if (call.arguments == true) {
                await callbacks.onPlay();
              }
              break;
          }
        });
        await _iosAudioChannel.invokeMethod('configurePlaybackSession');
        _iosHandler = await AudioService.init(
          builder: () => _BetterYtmAudioHandler(callbacks),
          config: const AudioServiceConfig(
            androidNotificationChannelId: 'com.betterytm.audio',
            androidNotificationChannelName: 'BetterYTM Playback',
          ),
        );
      } catch (e) {
        debugPrint('iOS media session init warning: $e');
      }
    }
  }

  void updateNowPlaying({
    required String id,
    required String title,
    required String artist,
    required String album,
    required String? artworkUrl,
    required int durationMs,
    required int positionMs,
    required bool isPlaying,
  }) {
    final handler = _iosHandler;
    if (handler == null) return;

    final mediaKey = '$id|$title|$artist|$album|$durationMs|$artworkUrl';
    if (mediaKey != _lastMediaKey) {
      _lastMediaKey = mediaKey;
      handler.mediaItem.add(
        MediaItem(
          id: id,
          title: title,
          artist: artist,
          album: album,
          duration: Duration(milliseconds: durationMs),
          artUri: artworkUrl != null && artworkUrl.startsWith('http')
              ? Uri.tryParse(artworkUrl)
              : null,
        ),
      );
    }

    final jumped = (_lastPositionMs < 0) || (positionMs - _lastPositionMs).abs() > 1500;
    if (_lastIsPlaying != isPlaying || jumped || mediaKey != _lastMediaKey) {
      _lastIsPlaying = isPlaying;
      _lastPositionMs = positionMs;
      handler.playbackState.add(
        PlaybackState(
          controls: [
            MediaControl.skipToPrevious,
            isPlaying ? MediaControl.pause : MediaControl.play,
            MediaControl.skipToNext,
          ],
          systemActions: const {
            MediaAction.seek,
            MediaAction.seekForward,
            MediaAction.seekBackward,
          },
          processingState: AudioProcessingState.ready,
          playing: isPlaying,
          updatePosition: Duration(milliseconds: positionMs),
        ),
      );
    }
  }

  void dispose() {
    if (!kIsWeb && Platform.isIOS) {
      _iosAudioChannel.setMethodCallHandler(null);
    }
  }
}

class _BetterYtmAudioHandler extends BaseAudioHandler with SeekHandler {
  _BetterYtmAudioHandler(this.callbacks);
  final MediaSessionCallbacks callbacks;

  @override
  Future<void> play() => callbacks.onPlay();

  @override
  Future<void> pause() => callbacks.onPause();

  @override
  Future<void> seek(Duration position) =>
      callbacks.onSeekMs(position.inMilliseconds);

  @override
  Future<void> skipToNext() => callbacks.onNext();

  @override
  Future<void> skipToPrevious() => callbacks.onPrevious();

  @override
  Future<void> stop() => callbacks.onStop();
}

/// Google Login & PO Token JS evaluation bridge:
/// - Linux: native `webkit2gtk-4.1` window via MethodChannel `com.betterytm/auth_webview`
/// - iOS: `webview_flutter` WKWebView modal + native `WKHTTPCookieStore` reader
class AuthWebViewBridge {
  static const _channel = MethodChannel('com.betterytm/auth_webview');

  static Future<String?> openGoogleLogin(BuildContext context) async {
    if (!kIsWeb && Platform.isLinux) {
      final result = await _channel.invokeMethod<String>('openGoogleLogin');
      return result;
    }
    if (!context.mounted) return null;
    return Navigator.of(context).push<String>(
      MaterialPageRoute(
        fullscreenDialog: true,
        builder: (_) => const _IosGoogleLoginPage(),
      ),
    );
  }

  static Future<String?> evalPoTokenJs(String script) async {
    if (!kIsWeb && Platform.isLinux) {
      return _channel.invokeMethod<String>('evalPoTokenJs', {'script': script});
    }
    return null;
  }
}

class _IosGoogleLoginPage extends StatefulWidget {
  const _IosGoogleLoginPage();

  @override
  State<_IosGoogleLoginPage> createState() => _IosGoogleLoginPageState();
}

class _IosGoogleLoginPageState extends State<_IosGoogleLoginPage> {
  static const _channel = MethodChannel('com.betterytm/auth_webview');
  late final WebViewController _controller;

  @override
  void initState() {
    super.initState();
    _controller = WebViewController()
      ..setJavaScriptMode(JavaScriptMode.unrestricted)
      ..loadRequest(
        Uri.parse(
          'https://accounts.google.com/ServiceLogin?service=youtube&continue=https://music.youtube.com/',
        ),
      );
  }

  Future<void> _captureCookies() async {
    try {
      // Read full WKHTTPCookieStore (including HttpOnly session cookies like SID/1PSID).
      if (!kIsWeb && Platform.isIOS) {
        final nativeCookies =
            await _channel.invokeMethod<String>('getGoogleCookies');
        if (nativeCookies != null && nativeCookies.trim().isNotEmpty) {
          if (mounted) {
            Navigator.of(context).pop(nativeCookies.trim());
          }
          return;
        }
      }
      final raw =
          await _controller.runJavaScriptReturningResult('document.cookie');
      var cleaned = raw.toString().trim();
      if (cleaned.length >= 2 &&
          cleaned.startsWith('"') &&
          cleaned.endsWith('"')) {
        cleaned = cleaned.substring(1, cleaned.length - 1);
      }
      if (mounted) {
        Navigator.of(context).pop(cleaned);
      }
    } catch (_) {
      if (mounted) {
        Navigator.of(context).pop('');
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('YouTube Music Sign In'),
        actions: [
          TextButton(
            onPressed: _captureCookies,
            child: const Text('Done'),
          ),
        ],
      ),
      body: WebViewWidget(controller: _controller),
    );
  }
}

/// iOS Neural Engine Core ML BeatThis bridge.
class CoreMlBeatBridge {
  static const _channel = MethodChannel('com.betterytm/coreml_beat');

  static Future<bool> isModelAvailable() async {
    if (kIsWeb || !Platform.isIOS) return false;
    return (await _channel.invokeMethod<bool>('isModelAvailable')) ?? false;
  }

  static Future<({Uint8List beat, Uint8List downbeat})?> infer(
    Uint8List melBytes,
  ) async {
    if (kIsWeb || !Platform.isIOS) return null;
    final res = await _channel.invokeMapMethod<String, dynamic>('infer', {
      'mel': melBytes,
    });
    if (res == null) return null;
    final beat = res['beat'] as Uint8List?;
    final downbeat = res['downbeat'] as Uint8List?;
    if (beat == null || downbeat == null) return null;
    return (beat: beat, downbeat: downbeat);
  }
}

/// Hybrid MV video player using `media_kit` (`libmpv`) for Song <-> Video mode.
class VideoPlaybackAdapter {
  VideoPlaybackAdapter();

  static bool _mediaKitInitialized = false;
  Player? _player;
  VideoController? _controller;

  VideoController? get controller => _controller;
  bool get isPlaying => _player?.state.playing ?? false;
  int get positionMs => _player?.state.position.inMilliseconds ?? 0;
  int get durationMs => _player?.state.duration.inMilliseconds ?? 0;
  double get volume => ((_player?.state.volume ?? 100.0) / 100.0).clamp(0.0, 1.0);
  Stream<Duration> get positionStream =>
      _player?.stream.position ?? const Stream<Duration>.empty();
  Stream<bool> get playingStream =>
      _player?.stream.playing ?? const Stream<bool>.empty();

  Future<void> openAndSeek({
    required String url,
    required Map<String, String> headers,
    required int positionMs,
    double volume = 1.0,
  }) async {
    if (!_mediaKitInitialized) {
      MediaKit.ensureInitialized();
      _mediaKitInitialized = true;
    }
    _player ??= Player();
    _controller ??= VideoController(_player!);
    await _player!.setVolume((volume.clamp(0.0, 1.0) * 100.0));
    await _player!.open(
      Media(
        url,
        httpHeaders: headers,
        start: positionMs > 0 ? Duration(milliseconds: positionMs) : null,
      ),
    );
    await _player!.play();
  }

  Future<void> play() async => _player?.play();

  Future<void> pause() async => _player?.pause();

  Future<void> seekMs(int positionMs) async =>
      _player?.seek(Duration(milliseconds: positionMs.clamp(0, 1 << 30)));

  Future<void> setVolume(double vol) async =>
      _player?.setVolume((vol.clamp(0.0, 1.0) * 100.0));

  Future<int> pauseAndPositionMs() async {
    final p = _player;
    if (p == null) return 0;
    final pos = p.state.position.inMilliseconds;
    await p.pause();
    return pos;
  }

  Future<void> dispose() async {
    await _player?.dispose();
    _player = null;
    _controller = null;
  }
}
