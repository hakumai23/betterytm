import 'package:betterytm/app/backdrop.dart';
import 'package:betterytm/app/providers.dart';
import 'package:betterytm/features/home/home_screen.dart';
import 'package:betterytm/features/home/search_screen.dart';
import 'package:betterytm/features/library/library_screen.dart';
import 'package:betterytm/features/lyrics/lyrics_view.dart';
import 'package:betterytm/features/party/party_screen.dart';
import 'package:betterytm/features/player/player_sheet.dart';
import 'package:betterytm/features/settings/settings_screen.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class BetterYtmAppShell extends ConsumerStatefulWidget {
  const BetterYtmAppShell({super.key});

  @override
  ConsumerState<BetterYtmAppShell> createState() => _BetterYtmAppShellState();
}

class _BetterYtmAppShellState extends ConsumerState<BetterYtmAppShell> {
  String? _lastTrackId;

  bool _isEditableFocused() {
    final primary = FocusManager.instance.primaryFocus;
    final ctx = primary?.context;
    if (ctx == null) return false;
    if (ctx.widget is EditableText) return true;
    return ctx.findAncestorWidgetOfExactType<EditableText>() != null;
  }

  @override
  Widget build(BuildContext context) {
    final navIndex = ref.watch(selectedNavIndexProvider);
    final palette = ref.watch(artworkPaletteProvider);
    final playbackAsync = ref.watch(playbackStateProvider);
    final snap = playbackAsync.valueOrNull;
    final expanded = ref.watch(playerExpandedProvider);
    final drawerOpen = ref.watch(desktopRightDrawerOpenProvider);
    final mvMode = ref.watch(mvModeProvider);

    if (snap?.currentTrack != null && snap!.currentTrack!.id != _lastTrackId) {
      _lastTrackId = snap.currentTrack!.id;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        exitMvModeIfActive(ref, resumeAudio: false);
        ref.read(trackSideEffectsProvider).syncTrack(snap.currentTrack);
      });
    }

    const pages = [
      HomeScreen(),
      SearchScreen(),
      LibraryScreen(),
      PartyScreen(),
      SettingsScreen(),
    ];

    final mainContent = IndexedStack(
      index: navIndex,
      children: pages,
    );

    return Focus(
      autofocus: true,
      onKeyEvent: (node, event) {
        if (event is! KeyDownEvent) return KeyEventResult.ignored;
        final ctrlPressed = HardwareKeyboard.instance.isControlPressed;
        if (ctrlPressed && event.logicalKey == LogicalKeyboardKey.keyK) {
          ref.read(selectedNavIndexProvider.notifier).state = 1;
          return KeyEventResult.handled;
        }
        if (_isEditableFocused()) {
          return KeyEventResult.ignored;
        }
        if (event.logicalKey == LogicalKeyboardKey.space) {
          toggleActivePlayPause(ref, snap);
          return KeyEventResult.handled;
        }
        if (event.logicalKey == LogicalKeyboardKey.arrowRight && snap != null) {
          final video = ref.read(videoAdapterProvider);
          final cur = mvMode ? video.positionMs : interpolatedPlayheadMs(snap);
          final maxDur = mvMode ? video.durationMs : snap.durationMs.toInt();
          final target = cur + 10000;
          seekActiveMs(ref, maxDur > 0 ? target.clamp(0, maxDur) : target);
          return KeyEventResult.handled;
        }
        if (event.logicalKey == LogicalKeyboardKey.arrowLeft && snap != null) {
          final cur = mvMode
              ? ref.read(videoAdapterProvider).positionMs
              : interpolatedPlayheadMs(snap);
          seekActiveMs(ref, (cur - 10000).clamp(0, 1 << 30));
          return KeyEventResult.handled;
        }
        return KeyEventResult.ignored;
      },
      child: Scaffold(
        backgroundColor: const Color(0xFF0A0A0E),
        body: AppleMeshBackdrop(
          palette: palette,
          animate: snap?.isPlaying == true || mvMode,
          child: SafeArea(
            child: LayoutBuilder(
              builder: (context, constraints) {
                final isDesktop = constraints.maxWidth >= 840;
                return Stack(
                  children: [
                    Offstage(
                      offstage: expanded,
                      child: isDesktop
                          ? _DesktopLayout(
                              navIndex: navIndex,
                              page: mainContent,
                              snap: snap,
                              drawerOpen: drawerOpen,
                              onSelectNav: (i) => ref
                                  .read(selectedNavIndexProvider.notifier)
                                  .state = i,
                              onToggleDrawer: () => ref
                                  .read(desktopRightDrawerOpenProvider.notifier)
                                  .state = !drawerOpen,
                              onExpandPlayer: () => ref
                                  .read(playerExpandedProvider.notifier)
                                  .state = true,
                            )
                          : _MobileLayout(
                              navIndex: navIndex,
                              page: mainContent,
                              snap: snap,
                              onSelectNav: (i) => ref
                                  .read(selectedNavIndexProvider.notifier)
                                  .state = i,
                              onExpandPlayer: () => ref
                                  .read(playerExpandedProvider.notifier)
                                  .state = true,
                            ),
                    ),
                    if (expanded)
                      Positioned.fill(
                        child: FullPlayerView(
                          snap: snap,
                          onClose: () {
                            exitMvModeIfActive(ref, resumeAudio: true);
                            ref.read(playerExpandedProvider.notifier).state =
                                false;
                          },
                        ),
                      ),
                  ],
                );
              },
            ),
          ),
        ),
      ),
    );
  }
}

class _DesktopLayout extends ConsumerWidget {
  const _DesktopLayout({
    required this.navIndex,
    required this.page,
    required this.snap,
    required this.drawerOpen,
    required this.onSelectNav,
    required this.onToggleDrawer,
    required this.onExpandPlayer,
  });

  final int navIndex;
  final Widget page;
  final rust_api.PlaybackStateDto? snap;
  final bool drawerOpen;
  final ValueChanged<int> onSelectNav;
  final VoidCallback onToggleDrawer;
  final VoidCallback onExpandPlayer;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    const items = [
      (Icons.home_rounded, 'Home'),
      (Icons.search_rounded, 'Search'),
      (Icons.library_music_rounded, 'Library'),
      (Icons.groups_rounded, 'Listen Together'),
      (Icons.tune_rounded, 'Settings'),
    ];

    return Column(
      children: [
        Expanded(
          child: Row(
            children: [
              Padding(
                padding: const EdgeInsets.all(12),
                child: SizedBox(
                  width: 224,
                  child: FrostedSurface(
                    padding: const EdgeInsets.symmetric(vertical: 16, horizontal: 10),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const Padding(
                          padding: EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                          child: Row(
                            children: [
                              Icon(Icons.music_note_rounded, color: Color(0xFFFA243C)),
                              SizedBox(width: 8),
                              Expanded(
                                child: Text(
                                  'BetterYTM',
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: TextStyle(
                                    fontSize: 19,
                                    fontWeight: FontWeight.w700,
                                    letterSpacing: -0.3,
                                  ),
                                ),
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(height: 12),
                        for (var i = 0; i < items.length; i++)
                          _SidebarTile(
                            icon: items[i].$1,
                            label: items[i].$2,
                            selected: i == navIndex,
                            onTap: () => onSelectNav(i),
                          ),
                        const Spacer(),
                        ListTile(
                          dense: true,
                          leading: Icon(
                            drawerOpen
                                ? Icons.lyrics_rounded
                                : Icons.lyrics_outlined,
                            color: Colors.white70,
                          ),
                          title: const Text('Lyrics & Queue'),
                          onTap: onToggleDrawer,
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 12),
                  child: FrostedSurface(
                    opacity: 0.22,
                    child: page,
                  ),
                ),
              ),
              if (drawerOpen)
                Padding(
                  padding: const EdgeInsets.all(12),
                  child: SizedBox(
                    width: 340,
                    child: FrostedSurface(
                      padding: const EdgeInsets.all(12),
                      child: LyricsView(compactHeader: true, snap: snap),
                    ),
                  ),
                ),
            ],
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 0, 12, 12),
          child: MiniPlayerBar(snap: snap, onExpand: onExpandPlayer),
        ),
      ],
    );
  }
}

class _SidebarTile extends StatelessWidget {
  const _SidebarTile({
    required this.icon,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 2),
      child: Material(
        color: selected
            ? const Color(0xFFFA243C).withValues(alpha: 0.24)
            : Colors.transparent,
        borderRadius: BorderRadius.circular(12),
        child: ListTile(
          dense: true,
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
          leading: Icon(
            icon,
            color: selected ? const Color(0xFFFA243C) : Colors.white70,
          ),
          title: Text(
            label,
            style: TextStyle(
              fontWeight: selected ? FontWeight.w600 : FontWeight.w400,
              color: selected ? Colors.white : Colors.white70,
            ),
          ),
          onTap: onTap,
        ),
      ),
    );
  }
}

class _MobileLayout extends StatelessWidget {
  const _MobileLayout({
    required this.navIndex,
    required this.page,
    required this.snap,
    required this.onSelectNav,
    required this.onExpandPlayer,
  });

  final int navIndex;
  final Widget page;
  final rust_api.PlaybackStateDto? snap;
  final ValueChanged<int> onSelectNav;
  final VoidCallback onExpandPlayer;

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        Positioned.fill(
          bottom: 136,
          child: page,
        ),
        Positioned(
          left: 12,
          right: 12,
          bottom: 72,
          child: MiniPlayerBar(snap: snap, onExpand: onExpandPlayer),
        ),
        Positioned(
          left: 12,
          right: 12,
          bottom: 8,
          child: FrostedSurface(
            borderRadius: BorderRadius.circular(24),
            padding: const EdgeInsets.symmetric(vertical: 4),
            child: NavigationBar(
              height: 54,
              backgroundColor: Colors.transparent,
              indicatorColor: const Color(0xFFFA243C).withValues(alpha: 0.25),
              selectedIndex: navIndex,
              onDestinationSelected: onSelectNav,
              destinations: const [
                NavigationDestination(
                  icon: Icon(Icons.home_outlined),
                  selectedIcon: Icon(Icons.home_rounded),
                  label: 'Home',
                ),
                NavigationDestination(
                  icon: Icon(Icons.search_rounded),
                  label: 'Search',
                ),
                NavigationDestination(
                  icon: Icon(Icons.library_music_outlined),
                  selectedIcon: Icon(Icons.library_music_rounded),
                  label: 'Library',
                ),
                NavigationDestination(
                  icon: Icon(Icons.groups_outlined),
                  selectedIcon: Icon(Icons.groups_rounded),
                  label: 'Party',
                ),
                NavigationDestination(
                  icon: Icon(Icons.tune_rounded),
                  label: 'Settings',
                ),
              ],
            ),
          ),
        ),
      ],
    );
  }
}
