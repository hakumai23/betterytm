import 'package:betterytm/app/backdrop.dart';
import 'package:betterytm/app/providers.dart';
import 'package:betterytm/features/lyrics/lyrics_view.dart';
import 'package:betterytm/features/player/eq_sheet.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:media_kit_video/media_kit_video.dart';

class MiniPlayerBar extends ConsumerWidget {
  const MiniPlayerBar({
    super.key,
    required this.snap,
    required this.onExpand,
  });

  final rust_api.PlaybackStateDto? snap;
  final VoidCallback onExpand;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final track = snap?.currentTrack;
    final backend = ref.read(backendProvider);
    final mvMode = ref.watch(mvModeProvider);
    final video = ref.watch(videoAdapterProvider);

    return StreamBuilder<bool>(
      stream: mvMode ? video.playingStream : const Stream<bool>.empty(),
      initialData: mvMode ? video.isPlaying : (snap?.isPlaying ?? false),
      builder: (context, playSnap) {
        final isPlaying = mvMode ? (playSnap.data ?? false) : (snap?.isPlaying ?? false);
        final dur = snap?.durationMs.toInt() ?? 0;
        final pos = mvMode ? video.positionMs : (snap?.positionMs.toInt() ?? 0);
        final progress = dur > 0 ? (pos / dur).clamp(0.0, 1.0) : 0.0;

        return GestureDetector(
          onTap: onExpand,
          child: FrostedSurface(
            borderRadius: BorderRadius.circular(18),
            padding: EdgeInsets.zero,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Padding(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                  child: Row(
                    children: [
                      _TrackArtworkBox(
                          url: track?.artworkUrl, size: 42, radius: 8),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              track?.title ?? 'Nothing Playing',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontWeight: FontWeight.w600,
                                fontSize: 14,
                              ),
                            ),
                            Text(
                              track != null
                                  ? '${track.artist} • ${track.sourceBadge}'
                                  : 'Pick a track to start listening',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontSize: 12,
                                color: Colors.white60,
                              ),
                            ),
                          ],
                        ),
                      ),
                      if (snap?.isBuffering == true && !mvMode)
                        const Padding(
                          padding: EdgeInsets.symmetric(horizontal: 8),
                          child: SizedBox(
                            width: 18,
                            height: 18,
                            child: CircularProgressIndicator(strokeWidth: 2),
                          ),
                        ),
                      IconButton(
                        icon: const Icon(Icons.skip_previous_rounded),
                        tooltip: 'Previous',
                        onPressed: track == null ? null : backend.previous,
                      ),
                      IconButton(
                        icon: Icon(
                          isPlaying
                              ? Icons.pause_rounded
                              : Icons.play_arrow_rounded,
                        ),
                        tooltip: isPlaying ? 'Pause' : 'Play',
                        onPressed: track == null
                            ? null
                            : () => toggleActivePlayPause(ref, snap),
                      ),
                      IconButton(
                        icon: const Icon(Icons.skip_next_rounded),
                        tooltip: 'Next',
                        onPressed: track == null ? null : backend.next,
                      ),
                    ],
                  ),
                ),
                ClipRRect(
                  borderRadius: const BorderRadius.vertical(
                    bottom: Radius.circular(18),
                  ),
                  child: LinearProgressIndicator(
                    minHeight: 2.5,
                    value: progress,
                    backgroundColor: Colors.white12,
                    color: const Color(0xFFFA243C),
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}

class FullPlayerView extends ConsumerStatefulWidget {
  const FullPlayerView({
    super.key,
    required this.snap,
    required this.onClose,
  });

  final rust_api.PlaybackStateDto? snap;
  final VoidCallback onClose;

  @override
  ConsumerState<FullPlayerView> createState() => _FullPlayerViewState();
}

class _FullPlayerViewState extends ConsumerState<FullPlayerView>
    with SingleTickerProviderStateMixin {
  late final Ticker _ticker;
  int _liveMs = 0;
  double? _dragMs;
  bool _mobileShowLyrics = false;
  bool _switchingMv = false;

  @override
  void initState() {
    super.initState();
    if (widget.snap != null) {
      _liveMs = interpolatedPlayheadMs(widget.snap!);
    }
    _ticker = createTicker((_) {
      final mvMode = ref.read(mvModeProvider);
      if (mvMode && _dragMs == null) {
        final vPos = ref.read(videoAdapterProvider).positionMs;
        if ((vPos - _liveMs).abs() >= 80) {
          setState(() => _liveMs = vPos);
        }
        return;
      }
      final snap = widget.snap;
      if (snap != null && snap.isPlaying && _dragMs == null) {
        final next = interpolatedPlayheadMs(snap);
        if ((next - _liveMs).abs() >= 80) {
          setState(() => _liveMs = next);
        }
      }
    });
    if (widget.snap?.isPlaying == true || ref.read(mvModeProvider)) {
      _ticker.start();
    }
  }

  @override
  void didUpdateWidget(covariant FullPlayerView oldWidget) {
    super.didUpdateWidget(oldWidget);
    final mvMode = ref.read(mvModeProvider);
    if (!mvMode && widget.snap != null && _dragMs == null) {
      _liveMs = interpolatedPlayheadMs(widget.snap!);
    }
    final activePlaying = widget.snap?.isPlaying == true || mvMode;
    if (activePlaying && !_ticker.isActive) {
      _ticker.start();
    } else if (!activePlaying && _ticker.isActive) {
      _ticker.stop();
    }
  }

  @override
  void dispose() {
    _ticker.dispose();
    super.dispose();
  }

  Future<void> _toggleMvMode(bool wantVideo) async {
    final track = widget.snap?.currentTrack;
    if (track == null || _switchingMv) return;
    final backend = ref.read(backendProvider);
    final video = ref.read(videoAdapterProvider);

    setState(() => _switchingMv = true);
    if (wantVideo) {
      final wasPlaying = widget.snap?.isPlaying == true;
      final pos = widget.snap != null ? interpolatedPlayheadMs(widget.snap!) : 0;
      try {
        await backend.pause();
        final resolved = await backend.resolveVideoStream(track.id);
        final headers = {
          for (final kv in resolved.headers) kv.key: kv.value,
        };
        await video.openAndSeek(
          url: resolved.url,
          headers: headers,
          positionMs: pos,
          volume: widget.snap?.volume ?? 1.0,
        );
        if (!mounted) {
          await video.pause();
          return;
        }
        ref.read(mvModeProvider.notifier).state = true;
        if (!_ticker.isActive) {
          _ticker.start();
        }
      } catch (e) {
        if (wasPlaying) {
          await backend.play().catchError((_) {});
        }
        if (mounted) {
          ScaffoldMessenger.of(context).showSnackBar(
            SnackBar(content: Text('Video switch failed: $e')),
          );
        }
      } finally {
        if (mounted) {
          setState(() => _switchingMv = false);
        }
      }
    } else {
      try {
        final pos = await video.pauseAndPositionMs();
        if (!mounted) return;
        ref.read(mvModeProvider.notifier).state = false;
        if (pos > 0) {
          await backend.seekMs(pos);
        }
        await backend.play();
      } catch (e) {
        if (mounted) {
          ScaffoldMessenger.of(context).showSnackBar(
            SnackBar(content: Text('Audio switch failed: $e')),
          );
        }
      } finally {
        if (mounted) {
          setState(() => _switchingMv = false);
        }
      }
    }
  }

  Future<void> _showQueueSheet() async {
    final backend = ref.read(backendProvider);
    final queue = await backend.getQueue();
    final curIndex = widget.snap?.currentIndex ?? 0;
    if (!mounted) return;
    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: const Color(0xFF14141B),
      isScrollControlled: true,
      builder: (ctx) => SafeArea(
        child: SizedBox(
          height: MediaQuery.of(ctx).size.height * 0.6,
          child: Column(
            children: [
              const Padding(
                padding: EdgeInsets.all(16),
                child: Text(
                  'Up Next Queue',
                  style: TextStyle(fontSize: 18, fontWeight: FontWeight.w700),
                ),
              ),
              Expanded(
                child: queue.isEmpty
                    ? const Center(child: Text('Queue is empty'))
                    : ListView.builder(
                        itemCount: queue.length,
                        itemBuilder: (_, i) {
                          final tr = queue[i];
                          final active = i == curIndex;
                          return ListTile(
                            leading: _TrackArtworkBox(
                              url: tr.artworkUrl,
                              size: 40,
                              radius: 6,
                            ),
                            title: Text(
                              tr.title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                color: active
                                    ? const Color(0xFFFA243C)
                                    : Colors.white,
                                fontWeight: active
                                    ? FontWeight.w700
                                    : FontWeight.w500,
                              ),
                            ),
                            subtitle: Text(
                              tr.artist,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                            trailing: active
                                ? const Icon(
                                    Icons.graphic_eq_rounded,
                                    color: Color(0xFFFA243C),
                                  )
                                : null,
                            onTap: () {
                              backend.playTracks(queue, i);
                              Navigator.of(ctx).pop();
                            },
                          );
                        },
                      ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  void _showEqSheet() {
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: const Color(0xFF14141B),
      isScrollControlled: true,
      builder: (_) => const EqAndAudioSheet(),
    );
  }

  @override
  Widget build(BuildContext context) {
    final snap = widget.snap;
    final track = snap?.currentTrack;
    final mvMode = ref.watch(mvModeProvider);

    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
          child: Row(
            children: [
              IconButton(
                icon: const Icon(Icons.keyboard_arrow_down_rounded, size: 30),
                tooltip: 'Collapse player',
                onPressed: widget.onClose,
              ),
              const SizedBox(width: 8),
              if (track != null)
                Chip(
                  label: Text(track.sourceBadge),
                  visualDensity: VisualDensity.compact,
                ),
              const Spacer(),
              if (track != null)
                SegmentedButton<bool>(
                  segments: const [
                    ButtonSegment(value: false, label: Text('Song')),
                    ButtonSegment(value: true, label: Text('Video')),
                  ],
                  selected: {mvMode},
                  onSelectionChanged: _switchingMv
                      ? null
                      : (set) => _toggleMvMode(set.first),
                ),
              const SizedBox(width: 8),
              if (track != null)
                IconButton(
                  icon: const Icon(Icons.download_for_offline_outlined),
                  tooltip: 'Download offline',
                  onPressed: () async {
                    final msg = ScaffoldMessenger.of(context);
                    try {
                      await ref.read(backendProvider).downloadTrack(track);
                      if (mounted) {
                        msg.showSnackBar(
                          SnackBar(content: Text('Saved ${track.title}')),
                        );
                      }
                    } catch (e) {
                      if (mounted) {
                        msg.showSnackBar(
                          SnackBar(content: Text('Download failed: $e')),
                        );
                      }
                    }
                  },
                ),
              IconButton(
                icon: const Icon(Icons.queue_music_rounded),
                tooltip: 'Queue',
                onPressed: _showQueueSheet,
              ),
              IconButton(
                icon: const Icon(Icons.equalizer_rounded),
                tooltip: 'EQ & Automix',
                onPressed: _showEqSheet,
              ),
            ],
          ),
        ),
        Expanded(
          child: LayoutBuilder(
            builder: (context, constraints) {
              final wide = constraints.maxWidth >= 840;
              final controlsPane = _buildControlsPane(context, snap, mvMode);
              if (wide) {
                return Padding(
                  padding: const EdgeInsets.fromLTRB(24, 4, 24, 20),
                  child: Row(
                    children: [
                      Expanded(child: controlsPane),
                      const SizedBox(width: 24),
                      Expanded(
                        child: FrostedSurface(
                          padding: const EdgeInsets.all(16),
                          child: LyricsView(snap: snap),
                        ),
                      ),
                    ],
                  ),
                );
              }
              return Column(
                children: [
                  Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 20),
                    child: SegmentedButton<bool>(
                      segments: const [
                        ButtonSegment(value: false, label: Text('Player')),
                        ButtonSegment(value: true, label: Text('Lyrics')),
                      ],
                      selected: {_mobileShowLyrics},
                      onSelectionChanged: (s) =>
                          setState(() => _mobileShowLyrics = s.first),
                    ),
                  ),
                  const SizedBox(height: 8),
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.fromLTRB(20, 0, 20, 16),
                      child: _mobileShowLyrics
                          ? FrostedSurface(
                              padding: const EdgeInsets.all(12),
                              child: LyricsView(snap: snap),
                            )
                          : controlsPane,
                    ),
                  ),
                ],
              );
            },
          ),
        ),
      ],
    );
  }

  Widget _buildControlsPane(
    BuildContext context,
    rust_api.PlaybackStateDto? snap,
    bool mvMode,
  ) {
    final backend = ref.read(backendProvider);
    final video = ref.watch(videoAdapterProvider);
    final track = snap?.currentTrack;
    final durMs = ((mvMode && video.durationMs > 0)
            ? video.durationMs
            : (snap?.durationMs.toInt() ?? 0))
        .clamp(0, 1 << 31);
    final curMs = (_dragMs?.round() ?? _liveMs).clamp(0, durMs > 0 ? durMs : 1);
    final sliderMax = durMs > 0 ? durMs.toDouble() : 1.0;
    final sliderVal = curMs.toDouble().clamp(0.0, sliderMax);
    final videoController = video.controller;

    return SingleChildScrollView(
      child: Column(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          const SizedBox(height: 8),
          Center(
            child: ClipRRect(
              borderRadius: BorderRadius.circular(20),
              child: Container(
                width: 280,
                height: mvMode ? 176 : 280,
                color: Colors.black38,
                child: mvMode && videoController != null
                    ? Video(controller: videoController)
                    : _TrackArtworkBox(
                        url: track?.artworkUrl,
                        size: 280,
                        radius: 20,
                      ),
              ),
            ),
          ),
          const SizedBox(height: 20),
          Text(
            track?.title ?? 'Nothing Playing',
            maxLines: 2,
            textAlign: TextAlign.center,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(fontSize: 22, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 4),
          Text(
            track?.artist ?? 'Select a song from Home, Search, or Library',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(fontSize: 15, color: Colors.white70),
          ),
          const SizedBox(height: 16),
          Slider(
            min: 0,
            max: sliderMax,
            value: sliderVal,
            activeColor: const Color(0xFFFA243C),
            onChanged: track == null
                ? null
                : (v) => setState(() => _dragMs = v),
            onChangeEnd: track == null
                ? null
                : (v) {
                    setState(() {
                      _liveMs = v.round();
                      _dragMs = null;
                    });
                    seekActiveMs(ref, v.round());
                  },
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Row(
              children: [
                Text(
                  formatDurationMs(curMs),
                  style: const TextStyle(fontSize: 12, color: Colors.white60),
                ),
                const Spacer(),
                Text(
                  formatDurationMs(durMs),
                  style: const TextStyle(fontSize: 12, color: Colors.white60),
                ),
              ],
            ),
          ),
          const SizedBox(height: 10),
          StreamBuilder<bool>(
            stream: mvMode ? video.playingStream : const Stream<bool>.empty(),
            initialData: mvMode ? video.isPlaying : (snap?.isPlaying ?? false),
            builder: (context, playSnap) {
              final isPlaying = mvMode
                  ? (playSnap.data ?? false)
                  : (snap?.isPlaying ?? false);
              return Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  IconButton(
                    iconSize: 36,
                    icon: const Icon(Icons.skip_previous_rounded),
                    onPressed: track == null ? null : backend.previous,
                  ),
                  const SizedBox(width: 16),
                  FilledButton(
                    style: FilledButton.styleFrom(
                      shape: const CircleBorder(),
                      padding: const EdgeInsets.all(18),
                      backgroundColor: Colors.white,
                      foregroundColor: Colors.black,
                    ),
                    onPressed: track == null
                        ? null
                        : () => toggleActivePlayPause(ref, snap),
                    child: Icon(
                      isPlaying
                          ? Icons.pause_rounded
                          : Icons.play_arrow_rounded,
                      size: 36,
                    ),
                  ),
                  const SizedBox(width: 16),
                  IconButton(
                    iconSize: 36,
                    icon: const Icon(Icons.skip_next_rounded),
                    onPressed: track == null ? null : backend.next,
                  ),
                ],
              );
            },
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              const Icon(Icons.volume_down_rounded,
                  size: 20, color: Colors.white60),
              Expanded(
                child: Slider(
                  min: 0,
                  max: 1,
                  value: (mvMode ? video.volume : (snap?.volume ?? 1.0))
                      .clamp(0.0, 1.0),
                  onChanged: (v) => setActiveVolume(ref, v),
                ),
              ),
              const Icon(Icons.volume_up_rounded,
                  size: 20, color: Colors.white60),
            ],
          ),
        ],
      ),
    );
  }
}

class _TrackArtworkBox extends StatelessWidget {
  const _TrackArtworkBox({
    required this.url,
    required this.size,
    required this.radius,
  });

  final String? url;
  final double size;
  final double radius;

  @override
  Widget build(BuildContext context) {
    return ClipRRect(
      borderRadius: BorderRadius.circular(radius),
      child: Container(
        width: size,
        height: size,
        color: Colors.white10,
        child: url != null && url!.startsWith('http')
            ? Image.network(
                url!,
                fit: BoxFit.cover,
                errorBuilder: (_, _, _) =>
                    Icon(Icons.music_note_rounded, size: size * 0.45),
              )
            : Icon(Icons.music_note_rounded, size: size * 0.45),
      ),
    );
  }
}
