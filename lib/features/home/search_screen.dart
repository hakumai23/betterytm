import 'package:betterytm/app/providers.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class SearchScreen extends ConsumerStatefulWidget {
  const SearchScreen({super.key});

  @override
  ConsumerState<SearchScreen> createState() => _SearchScreenState();
}

class _SearchScreenState extends ConsumerState<SearchScreen> {
  final _ctrl = TextEditingController();
  bool _loading = false;
  String? _error;
  rust_api.SearchResultDto? _results;
  int _searchSeq = 0;

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final q = _ctrl.text.trim();
    if (q.isEmpty) return;
    final seq = ++_searchSeq;
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final res = await ref.read(backendProvider).ytmSearch(q);
      if (mounted && seq == _searchSeq) {
        setState(() {
          _results = res;
          _loading = false;
        });
      }
    } catch (e) {
      if (mounted && seq == _searchSeq) {
        setState(() {
          _error = e.toString();
          _loading = false;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final res = _results;
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 12),
          child: TextField(
            controller: _ctrl,
            textInputAction: TextInputAction.search,
            onSubmitted: (_) => _submit(),
            decoration: InputDecoration(
              hintText: 'Songs, artists, albums on YouTube Music...',
              prefixIcon: const Icon(Icons.search_rounded),
              suffixIcon: IconButton(
                icon: const Icon(Icons.arrow_forward_rounded),
                onPressed: _submit,
              ),
              filled: true,
              fillColor: Colors.white.withValues(alpha: 0.08),
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(16),
                borderSide: BorderSide.none,
              ),
            ),
          ),
        ),
        if (_loading) const LinearProgressIndicator(minHeight: 2),
        if (_error != null)
          Padding(
            padding: const EdgeInsets.all(16),
            child: Text(_error!, style: const TextStyle(color: Colors.redAccent)),
          ),
        Expanded(
          child: res == null
              ? const Center(
                  child: Text(
                    'Search YouTube Music catalog or add lossless modules in Settings.',
                    style: TextStyle(color: Colors.white60),
                  ),
                )
              : ListView.builder(
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  itemCount: res.songs.length,
                  itemBuilder: (context, idx) {
                    final tr = res.songs[idx];
                    return TrackListTile(
                      track: tr,
                      onTap: () => ref
                          .read(backendProvider)
                          .playTracks(res.songs, idx),
                      onDownload: () async {
                        final msg = ScaffoldMessenger.of(context);
                        try {
                          await ref.read(backendProvider).downloadTrack(tr);
                          msg.showSnackBar(
                            SnackBar(content: Text('Downloaded ${tr.title}')),
                          );
                        } catch (e) {
                          msg.showSnackBar(
                            SnackBar(content: Text('Download failed: $e')),
                          );
                        }
                      },
                    );
                  },
                ),
        ),
      ],
    );
  }
}

class TrackListTile extends StatelessWidget {
  const TrackListTile({
    super.key,
    required this.track,
    required this.onTap,
    this.onDownload,
  });

  final rust_api.TrackDto track;
  final VoidCallback onTap;
  final VoidCallback? onDownload;

  @override
  Widget build(BuildContext context) {
    return ListTile(
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
      leading: ClipRRect(
        borderRadius: BorderRadius.circular(8),
        child: Container(
          width: 48,
          height: 48,
          color: Colors.white10,
          child: track.artworkUrl != null && track.artworkUrl!.startsWith('http')
              ? Image.network(
                  track.artworkUrl!,
                  fit: BoxFit.cover,
                  errorBuilder: (_, _, _) =>
                      const Icon(Icons.music_note_rounded),
                )
              : const Icon(Icons.music_note_rounded),
        ),
      ),
      title: Text(track.title, maxLines: 1, overflow: TextOverflow.ellipsis),
      subtitle: Text(
        '${track.artist} • ${track.sourceBadge}',
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: const TextStyle(color: Colors.white60, fontSize: 12),
      ),
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (track.durationMs > BigInt.zero)
            Text(
              formatDurationMs(track.durationMs.toInt()),
              style: const TextStyle(color: Colors.white54, fontSize: 12),
            ),
          if (onDownload != null)
            IconButton(
              icon: const Icon(Icons.download_for_offline_outlined),
              tooltip: 'Download offline',
              onPressed: onDownload,
            ),
        ],
      ),
      onTap: onTap,
    );
  }
}
