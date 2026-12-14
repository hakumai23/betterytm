import 'package:betterytm/app/providers.dart';
import 'package:betterytm/features/home/search_screen.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class LibraryScreen extends ConsumerStatefulWidget {
  const LibraryScreen({super.key});

  @override
  ConsumerState<LibraryScreen> createState() => _LibraryScreenState();
}

class _LibraryScreenState extends ConsumerState<LibraryScreen>
    with SingleTickerProviderStateMixin {
  late final TabController _tabs;
  List<rust_api.PlaylistSummaryDto> _playlists = const [];
  List<rust_api.DownloadDto> _downloads = const [];
  List<rust_api.TrackDto> _localTracks = const [];
  List<rust_api.WebDavEntryDto> _webdavEntries = const [];

  final _webdavUrlCtrl = TextEditingController();
  final _webdavUserCtrl = TextEditingController();
  final _webdavPassCtrl = TextEditingController();
  final _spotifyUrlCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    _tabs = TabController(length: 4, vsync: this);
    _refresh();
  }

  @override
  void dispose() {
    _tabs.dispose();
    _webdavUrlCtrl.dispose();
    _webdavUserCtrl.dispose();
    _webdavPassCtrl.dispose();
    _spotifyUrlCtrl.dispose();
    super.dispose();
  }

  Future<void> _refresh() async {
    final b = ref.read(backendProvider);
    try {
      final pls = await b.ytmLibraryPlaylists();
      if (mounted) setState(() => _playlists = pls);
    } catch (_) {}
    try {
      final dls = await b.listDownloads();
      if (mounted) setState(() => _downloads = dls);
    } catch (_) {}
    try {
      final locals = await b.searchLocalMusic('');
      if (mounted) setState(() => _localTracks = locals);
    } catch (_) {}
  }

  Future<void> _scanLocalFolder() async {
    final dir = await FilePicker.platform.getDirectoryPath();
    if (!mounted || dir == null) return;
    final list = await ref.read(backendProvider).scanLocalFolder(dir);
    if (mounted) {
      setState(() => _localTracks = list);
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('Indexed ${list.length} local tracks')),
      );
    }
  }

  Future<void> _browseWebdav([String relPath = '']) async {
    final base = _webdavUrlCtrl.text.trim();
    if (base.isEmpty) return;
    try {
      final entries = await ref.read(backendProvider).browseWebdav(
            baseUrl: base,
            username: _webdavUserCtrl.text.trim(),
            password: _webdavPassCtrl.text,
            relPath: relPath,
          );
      if (mounted) {
        setState(() => _webdavEntries = entries);
      }
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('WebDAV error: $e')),
        );
      }
    }
  }

  Future<void> _importSpotify() async {
    final url = _spotifyUrlCtrl.text.trim();
    if (url.isEmpty) return;
    try {
      final msg = await ref.read(backendProvider).importSpotify(url, null);
      await _refresh();
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
      }
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Spotify import failed: $e')),
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 4),
          child: Row(
            children: [
              const Text(
                'Library',
                style: TextStyle(fontSize: 26, fontWeight: FontWeight.w700),
              ),
              const Spacer(),
              IconButton(
                onPressed: _refresh,
                icon: const Icon(Icons.refresh_rounded),
              ),
            ],
          ),
        ),
        TabBar(
          controller: _tabs,
          isScrollable: true,
          tabs: const [
            Tab(text: 'Playlists'),
            Tab(text: 'Downloads'),
            Tab(text: 'Local Music'),
            Tab(text: 'WebDAV'),
          ],
        ),
        Expanded(
          child: TabBarView(
            controller: _tabs,
            children: [
              _buildPlaylistsTab(),
              _buildDownloadsTab(),
              _buildLocalTab(),
              _buildWebdavTab(),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildPlaylistsTab() {
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _spotifyUrlCtrl,
                decoration: const InputDecoration(
                  labelText: 'Import Spotify Playlist URL / ID',
                  border: OutlineInputBorder(),
                  isDense: true,
                ),
              ),
            ),
            const SizedBox(width: 8),
            FilledButton(
              onPressed: _importSpotify,
              child: const Text('Import'),
            ),
          ],
        ),
        const SizedBox(height: 16),
        if (_playlists.isEmpty)
          const Text('No playlists yet. Import from Spotify or sign in with Google.',
              style: TextStyle(color: Colors.white60)),
        for (final p in _playlists)
          ListTile(
            leading: const Icon(Icons.queue_music_rounded),
            title: Text(p.title),
            subtitle: Text(p.subtitle, style: const TextStyle(color: Colors.white60)),
            onTap: () async {
              final tracks = await ref.read(backendProvider).ytmPlaylistTracks(p.id);
              if (mounted && tracks.isNotEmpty) {
                await ref.read(backendProvider).playTracks(tracks, 0);
              }
            },
          ),
      ],
    );
  }

  Widget _buildDownloadsTab() {
    if (_downloads.isEmpty) {
      return const Center(
        child: Text('No offline tracks downloaded yet.',
            style: TextStyle(color: Colors.white60)),
      );
    }
    return ListView.builder(
      padding: const EdgeInsets.all(12),
      itemCount: _downloads.length,
      itemBuilder: (context, idx) {
        final d = _downloads[idx];
        final tr = rust_api.TrackDto(
          id: d.trackId,
          title: d.title,
          artist: d.artist,
          album: d.album,
          durationMs: BigInt.zero,
          artworkUrl: d.artworkUrl,
          sourceUri: d.filePath,
          sourceBadge: 'Offline ${d.format.toUpperCase()}',
        );
        return ListTile(
          leading: const Icon(Icons.offline_pin_rounded, color: Colors.greenAccent),
          title: Text(d.title),
          subtitle: Text('${d.artist} • ${(d.sizeBytes.toInt() / (1024 * 1024)).toStringAsFixed(1)} MB'),
          trailing: IconButton(
            icon: const Icon(Icons.delete_outline_rounded),
            onPressed: () async {
              await ref.read(backendProvider).deleteDownload(d.trackId);
              await _refresh();
            },
          ),
          onTap: () => ref.read(backendProvider).playTracks([tr], 0),
        );
      },
    );
  }

  Widget _buildLocalTab() {
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.all(12),
          child: Row(
            children: [
              FilledButton.icon(
                onPressed: _scanLocalFolder,
                icon: const Icon(Icons.folder_open_rounded),
                label: const Text('Scan Music Folder'),
              ),
              const SizedBox(width: 12),
              Text('${_localTracks.length} tracks indexed',
                  style: const TextStyle(color: Colors.white60)),
            ],
          ),
        ),
        Expanded(
          child: ListView.builder(
            itemCount: _localTracks.length,
            itemBuilder: (context, idx) => TrackListTile(
              track: _localTracks[idx],
              onTap: () => ref.read(backendProvider).playTracks(_localTracks, idx),
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildWebdavTab() {
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.all(12),
          child: Column(
            children: [
              TextField(
                controller: _webdavUrlCtrl,
                decoration: const InputDecoration(
                  labelText: 'WebDAV Server URL (e.g. https://nas.local/dav/music)',
                  isDense: true,
                  border: OutlineInputBorder(),
                ),
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _webdavUserCtrl,
                      decoration: const InputDecoration(
                        labelText: 'Username',
                        isDense: true,
                        border: OutlineInputBorder(),
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: TextField(
                      controller: _webdavPassCtrl,
                      obscureText: true,
                      decoration: const InputDecoration(
                        labelText: 'Password',
                        isDense: true,
                        border: OutlineInputBorder(),
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  FilledButton(
                    onPressed: () => _browseWebdav(''),
                    child: const Text('Connect'),
                  ),
                ],
              ),
            ],
          ),
        ),
        Expanded(
          child: ListView.builder(
            itemCount: _webdavEntries.length,
            itemBuilder: (context, idx) {
              final e = _webdavEntries[idx];
              return ListTile(
                leading: Icon(e.isDir ? Icons.folder_rounded : Icons.audio_file_rounded),
                title: Text(e.name),
                onTap: () {
                  if (e.isDir) {
                    _browseWebdav(e.href);
                  } else {
                    final base = _webdavUrlCtrl.text.trim();
                    final uri = Uri.parse(base).resolve(e.href).toString();
                    final tr = rust_api.TrackDto(
                      id: 'webdav:${e.href}',
                      title: e.name,
                      artist: 'WebDAV',
                      album: '',
                      durationMs: BigInt.zero,
                      sourceUri: uri,
                      sourceBadge: 'WebDAV',
                    );
                    ref.read(backendProvider).playTracks([tr], 0);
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
