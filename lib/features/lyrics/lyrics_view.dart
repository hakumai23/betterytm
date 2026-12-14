import 'package:betterytm/app/providers.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class LyricsView extends ConsumerStatefulWidget {
  const LyricsView({
    super.key,
    required this.snap,
    this.compactHeader = false,
  });

  final rust_api.PlaybackStateDto? snap;
  final bool compactHeader;

  @override
  ConsumerState<LyricsView> createState() => _LyricsViewState();
}

class _LyricsViewState extends ConsumerState<LyricsView>
    with SingleTickerProviderStateMixin {
  late final Ticker _ticker;
  final _scrollController = ScrollController();
  final _shareBoundaryKey = GlobalKey();
  int _liveMs = 0;
  int _lastActiveIndex = -1;
  bool _manualScrollLock = false;
  bool _translating = false;

  @override
  void initState() {
    super.initState();
    if (widget.snap != null) {
      _liveMs = interpolatedPlayheadMs(widget.snap!);
    }
    _ticker = createTicker((_) {
      if (ref.read(mvModeProvider)) {
        final vPos = ref.read(videoAdapterProvider).positionMs;
        if ((vPos - _liveMs).abs() >= 16) {
          setState(() => _liveMs = vPos);
        }
        return;
      }
      final snap = widget.snap;
      if (snap != null && snap.isPlaying) {
        final next = interpolatedPlayheadMs(snap);
        if ((next - _liveMs).abs() >= 16) {
          setState(() => _liveMs = next);
        }
      }
    });
    if (widget.snap?.isPlaying == true || ref.read(mvModeProvider)) {
      _ticker.start();
    }
  }

  @override
  void didUpdateWidget(covariant LyricsView oldWidget) {
    super.didUpdateWidget(oldWidget);
    final oldId = oldWidget.snap?.currentTrack?.id;
    final newId = widget.snap?.currentTrack?.id;
    if (oldId != newId) {
      _lastActiveIndex = -1;
      _manualScrollLock = false;
    }
    if (!ref.read(mvModeProvider) && widget.snap != null) {
      _liveMs = interpolatedPlayheadMs(widget.snap!);
    }
    final activePlaying =
        widget.snap?.isPlaying == true || ref.read(mvModeProvider);
    if (activePlaying && !_ticker.isActive) {
      _ticker.start();
    } else if (!activePlaying && _ticker.isActive) {
      _ticker.stop();
    }
  }

  @override
  void dispose() {
    _ticker.dispose();
    _scrollController.dispose();
    super.dispose();
  }

  Future<void> _toggleTranslate(rust_api.LyricsDocumentDto doc) async {
    final current = ref.read(showTranslationProvider);
    if (current) {
      ref.read(showTranslationProvider.notifier).state = false;
      return;
    }
    final alreadyTranslated = doc.lines.any((l) => l.translation != null);
    if (alreadyTranslated) {
      ref.read(showTranslationProvider.notifier).state = true;
      return;
    }
    final trackId = widget.snap?.currentTrack?.id;
    setState(() => _translating = true);
    try {
      final cfg = ref.read(translationSettingsProvider);
      final updated = await ref.read(backendProvider).translateLyrics(
            doc: doc,
            targetLang: cfg.targetLang,
            backendKind: cfg.backendKind,
            apiKey: cfg.apiKey.isEmpty ? null : cfg.apiKey,
            endpoint: cfg.endpoint.isEmpty ? null : cfg.endpoint,
            model: cfg.model.isEmpty ? null : cfg.model,
          );
      if (!mounted || widget.snap?.currentTrack?.id != trackId) return;
      ref.read(lyricsStateProvider.notifier).state = AsyncValue.data(updated);
      ref.read(showTranslationProvider.notifier).state = true;
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Translation failed: $e')),
        );
      }
    } finally {
      if (mounted) setState(() => _translating = false);
    }
  }

  Future<void> _switchProvider(rust_api.TrackDto track) async {
    final providers = await ref.read(backendProvider).listLyricsProviders();
    if (!mounted) return;
    final chosen = await showModalBottomSheet<String>(
      context: context,
      backgroundColor: const Color(0xFF1A1A24),
      builder: (ctx) => ListView(
        shrinkWrap: true,
        children: [
          const ListTile(
            title: Text('Switch Lyrics Source',
                style: TextStyle(fontWeight: FontWeight.w700)),
          ),
          for (final p in providers)
            ListTile(
              title: Text(p.displayName),
              subtitle: Text(p.id),
              onTap: () => Navigator.of(ctx).pop(p.id),
            ),
        ],
      ),
    );
    if (chosen == null || !mounted) return;
    ref.read(lyricsStateProvider.notifier).state = const AsyncValue.loading();
    ref.read(showTranslationProvider.notifier).state = false;
    try {
      final doc = await ref.read(backendProvider).fetchLyrics(
            videoId: track.id,
            title: track.title,
            artist: track.artist,
            album: track.album.isEmpty ? null : track.album,
            durationMs: track.durationMs.toInt(),
            forcedProviderId: chosen,
          );
      if (!mounted || widget.snap?.currentTrack?.id != track.id) return;
      setState(() {
        _lastActiveIndex = -1;
        _manualScrollLock = false;
      });
      ref.read(lyricsStateProvider.notifier).state = AsyncValue.data(doc);
    } catch (e, st) {
      if (!mounted || widget.snap?.currentTrack?.id != track.id) return;
      ref.read(lyricsStateProvider.notifier).state = AsyncValue.error(e, st);
    }
  }

  @override
  Widget build(BuildContext context) {
    final lyricsAsync = ref.watch(lyricsStateProvider);
    final showTranslation = ref.watch(showTranslationProvider);
    final track = widget.snap?.currentTrack;

    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          child: Row(
            children: [
              Text(
                'Lyrics',
                style: TextStyle(
                  fontSize: widget.compactHeader ? 16 : 20,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(width: 8),
              if (lyricsAsync.valueOrNull != null)
                Expanded(
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: Chip(
                      visualDensity: VisualDensity.compact,
                      label: Text(
                        lyricsAsync.valueOrNull!.providerName,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(fontSize: 11),
                      ),
                    ),
                  ),
                )
              else
                const Spacer(),
              if (lyricsAsync.valueOrNull != null)
                IconButton(
                  tooltip: 'Translate Lyrics',
                  icon: _translating
                      ? const SizedBox(
                          width: 18,
                          height: 18,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        )
                      : Icon(
                          Icons.translate_rounded,
                          color: showTranslation
                              ? const Color(0xFFFA243C)
                              : Colors.white70,
                        ),
                  onPressed: _translating
                      ? null
                      : () => _toggleTranslate(lyricsAsync.valueOrNull!),
                ),
              if (track != null)
                IconButton(
                  tooltip: 'Switch Lyrics Provider',
                  icon: const Icon(Icons.swap_horiz_rounded),
                  onPressed: () => _switchProvider(track),
                ),
              if (_manualScrollLock)
                TextButton(
                  onPressed: () => setState(() => _manualScrollLock = false),
                  child: const Text('Resync'),
                ),
            ],
          ),
        ),
        Expanded(
          child: lyricsAsync.when(
            loading: () => const Center(child: CircularProgressIndicator()),
            error: (e, _) => Center(
              child: Text(
                'No lyrics available\n$e',
                textAlign: TextAlign.center,
                style: const TextStyle(color: Colors.white60),
              ),
            ),
            data: (doc) {
              if (doc == null || doc.lines.isEmpty) {
                return const Center(
                  child: Text(
                    'Play a track to display word-synced lyrics.',
                    style: TextStyle(color: Colors.white54),
                  ),
                );
              }
              final activeIdx = _findActiveLineIndex(doc.lines, _liveMs);
              if (activeIdx != _lastActiveIndex &&
                  !_manualScrollLock &&
                  activeIdx >= 0) {
                _lastActiveIndex = activeIdx;
                WidgetsBinding.instance.addPostFrameCallback((_) {
                  if (!mounted || !_scrollController.hasClients) return;
                  final targetOffset = (activeIdx * 66.0 - 140.0)
                      .clamp(0.0, _scrollController.position.maxScrollExtent);
                  _scrollController.animateTo(
                    targetOffset,
                    duration: const Duration(milliseconds: 360),
                    curve: Curves.easeOutCubic,
                  );
                });
              }

              return NotificationListener<ScrollNotification>(
                onNotification: (n) {
                  if (n is UserScrollNotification) {
                    setState(() => _manualScrollLock = true);
                  }
                  return false;
                },
                child: RepaintBoundary(
                  key: _shareBoundaryKey,
                  child: ListView.builder(
                    controller: _scrollController,
                    padding: const EdgeInsets.symmetric(
                        horizontal: 14, vertical: 28),
                    itemCount: doc.lines.length,
                    itemBuilder: (context, idx) {
                      final line = doc.lines[idx];
                      final isActive = idx == activeIdx;
                      final isPast = !isActive &&
                          line.endMs > BigInt.zero &&
                          _liveMs > line.endMs.toInt();
                      return _LyricLineWidget(
                        line: line,
                        liveMs: _liveMs,
                        isActive: isActive,
                        isPast: isPast,
                        showTranslation: showTranslation,
                        onTap: () {
                          if (line.startMs > BigInt.zero) {
                            seekActiveMs(ref, line.startMs.toInt());
                          }
                        },
                      );
                    },
                  ),
                ),
              );
            },
          ),
        ),
      ],
    );
  }

  int _findActiveLineIndex(List<rust_api.LyricLineDto> lines, int ms) {
    for (var i = lines.length - 1; i >= 0; i--) {
      if (ms >= lines[i].startMs.toInt() &&
          (lines[i].endMs == BigInt.zero || ms <= lines[i].endMs.toInt())) {
        return i;
      }
    }
    return -1;
  }
}

class _LyricLineWidget extends StatelessWidget {
  const _LyricLineWidget({
    required this.line,
    required this.liveMs,
    required this.isActive,
    required this.isPast,
    required this.showTranslation,
    required this.onTap,
  });

  final rust_api.LyricLineDto line;
  final int liveMs;
  final bool isActive;
  final bool isPast;
  final bool showTranslation;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    if (line.isInstrumental) {
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 14),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: List.generate(3, (i) {
            final opacity = isActive ? 0.85 : 0.25;
            return Container(
              margin: const EdgeInsets.symmetric(horizontal: 4),
              width: 8,
              height: 8,
              decoration: BoxDecoration(
                color: Colors.white.withValues(alpha: opacity),
                shape: BoxShape.circle,
              ),
            );
          }),
        ),
      );
    }

    final align = switch (line.alignment) {
      'end' => Alignment.centerRight,
      'center' => Alignment.center,
      _ => Alignment.centerLeft,
    };
    final textAlign = switch (line.alignment) {
      'end' => TextAlign.right,
      'center' => TextAlign.center,
      _ => TextAlign.left,
    };

    final start = line.startMs.toInt();
    final end = line.endMs.toInt();
    final lineProgress = (end > start)
        ? ((liveMs - start) / (end - start)).clamp(0.0, 1.0)
        : (isActive ? 1.0 : 0.0);

    return GestureDetector(
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 220),
        padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 6),
        alignment: align,
        child: Column(
          crossAxisAlignment: switch (line.alignment) {
            'end' => CrossAxisAlignment.end,
            'center' => CrossAxisAlignment.center,
            _ => CrossAxisAlignment.start,
          },
          children: [
            if (line.spans.length > 1 && isActive)
              Wrap(
                alignment: switch (line.alignment) {
                  'end' => WrapAlignment.end,
                  'center' => WrapAlignment.center,
                  _ => WrapAlignment.start,
                },
                children: line.spans.map((span) {
                  final ss = span.startMs.toInt();
                  final se = span.endMs.toInt();
                  final sp = se > ss
                      ? ((liveMs - ss) / (se - ss)).clamp(0.0, 1.0)
                      : 1.0;
                  final color = Color.lerp(
                    Colors.white.withValues(alpha: 0.42),
                    Colors.white,
                    sp,
                  )!;
                  return Text(
                    span.text,
                    style: TextStyle(
                      fontSize: 22,
                      fontWeight: FontWeight.w800,
                      height: 1.25,
                      color: color,
                    ),
                  );
                }).toList(),
              )
            else
              Text(
                line.text,
                textAlign: textAlign,
                style: TextStyle(
                  fontSize: isActive ? 22 : 18,
                  fontWeight: isActive ? FontWeight.w800 : FontWeight.w600,
                  height: 1.25,
                  color: isActive
                      ? Colors.white
                      : Colors.white.withValues(alpha: isPast ? 0.35 : 0.55),
                ),
              ),
            if (line.backgroundText != null)
              Padding(
                padding: const EdgeInsets.only(top: 4),
                child: Text(
                  line.backgroundText!,
                  textAlign: textAlign,
                  style: TextStyle(
                    fontSize: 14,
                    fontStyle: FontStyle.italic,
                    color: Colors.white.withValues(alpha: isActive ? 0.78 : 0.40),
                  ),
                ),
              ),
            if (showTranslation && line.translation != null)
              Padding(
                padding: const EdgeInsets.only(top: 5),
                child: ShaderMask(
                  shaderCallback: (bounds) => LinearGradient(
                    stops: [lineProgress, (lineProgress + 0.08).clamp(0.0, 1.0)],
                    colors: [
                      const Color(0xFFFFD1DC),
                      Colors.white.withValues(alpha: 0.45),
                    ],
                  ).createShader(bounds),
                  child: Text(
                    line.translation!,
                    textAlign: textAlign,
                    style: const TextStyle(
                      fontSize: 15,
                      fontWeight: FontWeight.w500,
                      color: Colors.white,
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}
