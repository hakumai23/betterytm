import 'package:betterytm/app/providers.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class HomeScreen extends ConsumerStatefulWidget {
  const HomeScreen({super.key});

  @override
  ConsumerState<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends ConsumerState<HomeScreen> {
  Future<List<rust_api.HomeSectionDto>>? _homeFuture;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _homeFuture ??= ref.read(backendProvider).ytmHome();
  }

  void _reload() {
    setState(() {
      _homeFuture = ref.read(backendProvider).ytmHome();
    });
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 8),
          child: Row(
            children: [
              const Text(
                'Listen Now',
                style: TextStyle(fontSize: 26, fontWeight: FontWeight.w700),
              ),
              const Spacer(),
              IconButton(
                tooltip: 'Refresh Home',
                icon: const Icon(Icons.refresh_rounded),
                onPressed: _reload,
              ),
            ],
          ),
        ),
        Expanded(
          child: FutureBuilder<List<rust_api.HomeSectionDto>>(
            future: _homeFuture,
            builder: (context, snapshot) {
              if (snapshot.connectionState == ConnectionState.waiting) {
                return const Center(child: CircularProgressIndicator());
              }
              if (snapshot.hasError) {
                return Center(
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const Icon(Icons.cloud_off_rounded, size: 42, color: Colors.white54),
                        const SizedBox(height: 12),
                        Text(
                          'Could not load YouTube Music Home\n${snapshot.error}',
                          textAlign: TextAlign.center,
                          style: const TextStyle(color: Colors.white70),
                        ),
                        const SizedBox(height: 12),
                        FilledButton.tonal(
                          onPressed: _reload,
                          child: const Text('Retry'),
                        ),
                      ],
                    ),
                  ),
                );
              }
              final sections = snapshot.data ?? const [];
              if (sections.isEmpty) {
                return const Center(
                  child: Text(
                    'Search for songs or sign in under Settings to personalize your Home feed.',
                    style: TextStyle(color: Colors.white70),
                  ),
                );
              }
              return ListView.builder(
                padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
                itemCount: sections.length,
                itemBuilder: (context, idx) {
                  final sec = sections[idx];
                  return _HomeSectionRow(
                    section: sec,
                    onPlayTrack: (trackIdx) => ref
                        .read(backendProvider)
                        .playTracks(sec.items, trackIdx),
                  );
                },
              );
            },
          ),
        ),
      ],
    );
  }
}

class _HomeSectionRow extends StatelessWidget {
  const _HomeSectionRow({
    required this.section,
    required this.onPlayTrack,
  });

  final rust_api.HomeSectionDto section;
  final ValueChanged<int> onPlayTrack;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(bottom: 24),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            section.title,
            style: const TextStyle(fontSize: 19, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 10),
          SizedBox(
            height: 196,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              itemCount: section.items.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (context, i) {
                final tr = section.items[i];
                return InkWell(
                  onTap: () => onPlayTrack(i),
                  borderRadius: BorderRadius.circular(14),
                  child: SizedBox(
                    width: 142,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        ClipRRect(
                          borderRadius: BorderRadius.circular(14),
                          child: Container(
                            width: 142,
                            height: 142,
                            color: Colors.white10,
                            child: tr.artworkUrl != null &&
                                    tr.artworkUrl!.startsWith('http')
                                ? Image.network(
                                    tr.artworkUrl!,
                                    fit: BoxFit.cover,
                                    errorBuilder: (_, _, _) => const Icon(
                                      Icons.music_note_rounded,
                                      size: 40,
                                    ),
                                  )
                                : const Icon(Icons.music_note_rounded, size: 40),
                          ),
                        ),
                        const SizedBox(height: 6),
                        Text(
                          tr.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontWeight: FontWeight.w600),
                        ),
                        Text(
                          tr.artist,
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
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
