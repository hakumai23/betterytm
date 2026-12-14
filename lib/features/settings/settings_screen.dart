import 'package:betterytm/app/backdrop.dart';
import 'package:betterytm/app/providers.dart';
import 'package:betterytm/platform/media_session.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class SettingsScreen extends ConsumerStatefulWidget {
  const SettingsScreen({super.key});

  @override
  ConsumerState<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends ConsumerState<SettingsScreen> {
  bool _loggedIn = false;
  List<rust_api.LyricsProviderDto> _lyricsProviders = const [];
  List<rust_api.AddonModuleDto> _modules = const [];
  bool _discordRpc = true;

  final _poTokenUrlCtrl = TextEditingController();
  final _addonUrlCtrl = TextEditingController();
  late final TextEditingController _aiEndpointCtrl;
  late final TextEditingController _aiModelCtrl;
  late final TextEditingController _aiKeyCtrl;
  final _lfmKeyCtrl = TextEditingController();
  final _lfmSecretCtrl = TextEditingController();
  final _lfmSessionCtrl = TextEditingController();
  final _lbTokenCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    final transCfg = ref.read(translationSettingsProvider);
    _aiEndpointCtrl = TextEditingController(text: transCfg.endpoint);
    _aiModelCtrl = TextEditingController(text: transCfg.model);
    _aiKeyCtrl = TextEditingController(text: transCfg.apiKey);
    _loadAll();
  }

  @override
  void dispose() {
    _poTokenUrlCtrl.dispose();
    _addonUrlCtrl.dispose();
    _aiEndpointCtrl.dispose();
    _aiModelCtrl.dispose();
    _aiKeyCtrl.dispose();
    _lfmKeyCtrl.dispose();
    _lfmSecretCtrl.dispose();
    _lfmSessionCtrl.dispose();
    _lbTokenCtrl.dispose();
    super.dispose();
  }

  Future<void> _loadAll() async {
    final b = ref.read(backendProvider);
    try {
      final logged = await b.isGoogleLoggedIn();
      if (mounted) setState(() => _loggedIn = logged);
    } catch (_) {}
    try {
      final providers = await b.listLyricsProviders();
      if (mounted) setState(() => _lyricsProviders = providers);
    } catch (_) {}
    try {
      final modules = await b.listSourceModules();
      if (mounted) setState(() => _modules = modules);
    } catch (_) {}
  }

  Future<void> _googleSignInWebView() async {
    final cookie = await AuthWebViewBridge.openGoogleLogin(context);
    if (!mounted || cookie == null || cookie.trim().isEmpty) return;
    final ok = await ref
        .read(backendProvider)
        .setGoogleAuthCookies('Google Account', cookie);
    if (mounted) {
      setState(() => _loggedIn = ok);
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            ok ? 'YouTube Music cookies saved' : 'Missing SAPISID in cookies',
          ),
        ),
      );
    }
  }

  Future<void> _pasteCookiesDialog() async {
    final submitted = await showDialog<String>(
      context: context,
      builder: (_) => const _CookiePasteDialog(),
    );
    if (!mounted || submitted == null || submitted.trim().isEmpty) return;
    final ok = await ref
        .read(backendProvider)
        .setGoogleAuthCookies('Google Account', submitted.trim());
    if (mounted) {
      setState(() => _loggedIn = ok);
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            ok ? 'YouTube Music cookies saved' : 'Missing SAPISID in cookies',
          ),
        ),
      );
    }
  }

  void _syncTranslationSettings({
    String? targetLang,
    String? backendKind,
  }) {
    final cur = ref.read(translationSettingsProvider);
    ref.read(translationSettingsProvider.notifier).state = (
      targetLang: targetLang ?? cur.targetLang,
      backendKind: backendKind ?? cur.backendKind,
      apiKey: _aiKeyCtrl.text.trim(),
      endpoint: _aiEndpointCtrl.text.trim(),
      model: _aiModelCtrl.text.trim(),
    );
  }

  void _moveLyricsProvider(int index, int delta) {
    final next = List<rust_api.LyricsProviderDto>.from(_lyricsProviders);
    final target = index + delta;
    if (target < 0 || target >= next.length) return;
    final item = next.removeAt(index);
    next.insert(target, item);
    final reindexed = [
      for (var i = 0; i < next.length; i++)
        rust_api.LyricsProviderDto(
          id: next[i].id,
          displayName: next[i].displayName,
          enabled: next[i].enabled,
          priority: i,
          customBaseUrl: next[i].customBaseUrl,
        ),
    ];
    setState(() => _lyricsProviders = reindexed);
    ref.read(backendProvider).saveLyricsProviders(reindexed);
  }

  void _toggleLyricsProvider(int index, bool enabled) {
    final next = [
      for (var i = 0; i < _lyricsProviders.length; i++)
        rust_api.LyricsProviderDto(
          id: _lyricsProviders[i].id,
          displayName: _lyricsProviders[i].displayName,
          enabled: i == index ? enabled : _lyricsProviders[i].enabled,
          priority: i,
          customBaseUrl: _lyricsProviders[i].customBaseUrl,
        ),
    ];
    setState(() => _lyricsProviders = next);
    ref.read(backendProvider).saveLyricsProviders(next);
  }

  Future<void> _addSourceModule() async {
    final url = _addonUrlCtrl.text.trim();
    if (url.isEmpty) return;
    try {
      await ref.read(backendProvider).addSourceModule(url);
      if (!mounted) return;
      _addonUrlCtrl.clear();
      await _loadAll();
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Add module failed: $e')),
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final transCfg = ref.watch(translationSettingsProvider);

    return Padding(
      padding: const EdgeInsets.all(20),
      child: ListView(
        children: [
          const Text(
            'Settings',
            style: TextStyle(fontSize: 26, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 16),
          _SectionCard(
            title: 'YouTube Music Account & PO Token',
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(
                      _loggedIn
                          ? Icons.verified_user_rounded
                          : Icons.person_outline_rounded,
                      color: _loggedIn ? Colors.greenAccent : Colors.white54,
                    ),
                    const SizedBox(width: 8),
                    Text(_loggedIn ? 'Signed in (SAPISID active)' : 'Guest mode'),
                    const Spacer(),
                    if (_loggedIn)
                      TextButton(
                        onPressed: () async {
                          await ref.read(backendProvider).logoutGoogleAccount();
                          if (mounted) setState(() => _loggedIn = false);
                        },
                        child: const Text('Logout'),
                      ),
                  ],
                ),
                const SizedBox(height: 10),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    FilledButton.icon(
                      onPressed: _googleSignInWebView,
                      icon: const Icon(Icons.login_rounded),
                      label: const Text('Sign in via WebView'),
                    ),
                    OutlinedButton(
                      onPressed: _pasteCookiesDialog,
                      child: const Text('Paste Cookies'),
                    ),
                  ],
                ),
                const SizedBox(height: 14),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _poTokenUrlCtrl,
                        decoration: const InputDecoration(
                          labelText: 'External PO Token Server URL',
                          hintText: 'http://127.0.0.1:4416',
                          border: OutlineInputBorder(),
                          isDense: true,
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    FilledButton.tonal(
                      onPressed: () async {
                        final raw = _poTokenUrlCtrl.text.trim();
                        await ref
                            .read(backendProvider)
                            .setExternalPotokenUrl(raw.isEmpty ? null : raw);
                        if (context.mounted) {
                          ScaffoldMessenger.of(context).showSnackBar(
                            const SnackBar(content: Text('PO Token URL updated')),
                          );
                        }
                      },
                      child: const Text('Apply'),
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 16),
          _SectionCard(
            title: 'Lyrics Providers & Priority',
            child: Column(
              children: [
                for (var i = 0; i < _lyricsProviders.length; i++)
                  ListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    title: Text(_lyricsProviders[i].displayName),
                    subtitle: Text(
                      _lyricsProviders[i].customBaseUrl ?? _lyricsProviders[i].id,
                      style:
                          const TextStyle(fontSize: 12, color: Colors.white54),
                    ),
                    trailing: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        IconButton(
                          icon:
                              const Icon(Icons.arrow_upward_rounded, size: 18),
                          onPressed:
                              i == 0 ? null : () => _moveLyricsProvider(i, -1),
                        ),
                        IconButton(
                          icon: const Icon(Icons.arrow_downward_rounded,
                              size: 18),
                          onPressed: i == _lyricsProviders.length - 1
                              ? null
                              : () => _moveLyricsProvider(i, 1),
                        ),
                        Switch(
                          value: _lyricsProviders[i].enabled,
                          onChanged: (v) => _toggleLyricsProvider(i, v),
                        ),
                      ],
                    ),
                  ),
              ],
            ),
          ),
          const SizedBox(height: 16),
          _SectionCard(
            title: 'Lyrics Translation',
            child: Column(
              children: [
                Row(
                  children: [
                    Expanded(
                      child: InputDecorator(
                        decoration: const InputDecoration(
                          labelText: 'Target Language',
                          border: OutlineInputBorder(),
                          isDense: true,
                          contentPadding:
                              EdgeInsets.symmetric(horizontal: 12, vertical: 4),
                        ),
                        child: DropdownButtonHideUnderline(
                          child: DropdownButton<String>(
                            isExpanded: true,
                            value: transCfg.targetLang,
                            items: const [
                              DropdownMenuItem(
                                  value: 'ja', child: Text('Japanese (ja)')),
                              DropdownMenuItem(
                                  value: 'en', child: Text('English (en)')),
                              DropdownMenuItem(
                                  value: 'ko', child: Text('Korean (ko)')),
                              DropdownMenuItem(
                                  value: 'zh-CN',
                                  child: Text('Chinese (zh-CN)')),
                              DropdownMenuItem(
                                  value: 'es', child: Text('Spanish (es)')),
                              DropdownMenuItem(
                                  value: 'fr', child: Text('French (fr)')),
                            ],
                            onChanged: (lang) {
                              if (lang != null) {
                                _syncTranslationSettings(targetLang: lang);
                              }
                            },
                          ),
                        ),
                      ),
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: InputDecorator(
                        decoration: const InputDecoration(
                          labelText: 'Backend',
                          border: OutlineInputBorder(),
                          isDense: true,
                          contentPadding:
                              EdgeInsets.symmetric(horizontal: 12, vertical: 4),
                        ),
                        child: DropdownButtonHideUnderline(
                          child: DropdownButton<String>(
                            isExpanded: true,
                            value: transCfg.backendKind,
                            items: const [
                              DropdownMenuItem(
                                  value: 'google',
                                  child: Text('Google Translate')),
                              DropdownMenuItem(
                                  value: 'openai',
                                  child: Text('OpenAI-Compatible')),
                              DropdownMenuItem(
                                  value: 'gemini', child: Text('Gemini AI')),
                            ],
                            onChanged: (kind) {
                              if (kind != null) {
                                _syncTranslationSettings(backendKind: kind);
                              }
                            },
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
                if (transCfg.backendKind != 'google') ...[
                  const SizedBox(height: 10),
                  TextField(
                    controller: _aiEndpointCtrl,
                    decoration: const InputDecoration(
                      labelText: 'API Endpoint',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                    onChanged: (_) => _syncTranslationSettings(),
                  ),
                  const SizedBox(height: 8),
                  TextField(
                    controller: _aiModelCtrl,
                    decoration: const InputDecoration(
                      labelText: 'Model Name',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                    onChanged: (_) => _syncTranslationSettings(),
                  ),
                  const SizedBox(height: 8),
                  TextField(
                    controller: _aiKeyCtrl,
                    obscureText: true,
                    decoration: const InputDecoration(
                      labelText: 'API Key',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                    onChanged: (_) => _syncTranslationSettings(),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(height: 16),
          _SectionCard(
            title: 'External Source Modules (BitChord Addons)',
            child: Column(
              children: [
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _addonUrlCtrl,
                        decoration: const InputDecoration(
                          labelText: 'Module Base URL (manifest.json)',
                          hintText: 'https://addon.example.com',
                          border: OutlineInputBorder(),
                          isDense: true,
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    FilledButton.tonal(
                      onPressed: _addSourceModule,
                      child: const Text('Add'),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                for (final m in _modules)
                  ListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    title: Text('${m.name} v${m.version}'),
                    subtitle: Text(
                      m.baseUrl,
                      style:
                          const TextStyle(fontSize: 12, color: Colors.white54),
                    ),
                    trailing: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Switch(
                          value: m.enabled,
                          onChanged: (v) async {
                            await ref.read(backendProvider).toggleSourceModule(
                                  m.id,
                                  v,
                                  m.settingsValuesJson,
                                );
                            await _loadAll();
                          },
                        ),
                        IconButton(
                          icon: const Icon(Icons.delete_outline_rounded),
                          onPressed: () async {
                            await ref
                                .read(backendProvider)
                                .removeSourceModule(m.id);
                            await _loadAll();
                          },
                        ),
                      ],
                    ),
                  ),
              ],
            ),
          ),
          const SizedBox(height: 16),
          _SectionCard(
            title: 'Scrobbling & Desktop Integration',
            child: Column(
              children: [
                TextField(
                  controller: _lfmKeyCtrl,
                  decoration: const InputDecoration(
                    labelText: 'Last.fm API Key',
                    border: OutlineInputBorder(),
                    isDense: true,
                  ),
                ),
                const SizedBox(height: 8),
                TextField(
                  controller: _lfmSecretCtrl,
                  obscureText: true,
                  decoration: const InputDecoration(
                    labelText: 'Last.fm API Secret',
                    border: OutlineInputBorder(),
                    isDense: true,
                  ),
                ),
                const SizedBox(height: 8),
                TextField(
                  controller: _lfmSessionCtrl,
                  decoration: const InputDecoration(
                    labelText: 'Last.fm Session Key',
                    border: OutlineInputBorder(),
                    isDense: true,
                  ),
                ),
                const SizedBox(height: 8),
                TextField(
                  controller: _lbTokenCtrl,
                  obscureText: true,
                  decoration: const InputDecoration(
                    labelText: 'ListenBrainz User Token',
                    border: OutlineInputBorder(),
                    isDense: true,
                  ),
                ),
                const SizedBox(height: 10),
                Row(
                  children: [
                    FilledButton.tonal(
                      onPressed: () async {
                        await ref.read(backendProvider).saveScrobbleSettings(
                              lastfmApiKey: _lfmKeyCtrl.text.trim(),
                              lastfmApiSecret: _lfmSecretCtrl.text.trim(),
                              lastfmSessionKey: _lfmSessionCtrl.text.trim(),
                              listenbrainzToken: _lbTokenCtrl.text.trim(),
                            );
                        if (context.mounted) {
                          ScaffoldMessenger.of(context).showSnackBar(
                            const SnackBar(
                                content: Text('Scrobble settings saved')),
                          );
                        }
                      },
                      child: const Text('Save Scrobble'),
                    ),
                    const SizedBox(width: 8),
                    OutlinedButton(
                      onPressed: () =>
                          ref.read(backendProvider).triggerScrobbleCurrent(),
                      child: const Text('Scrobble Now'),
                    ),
                  ],
                ),
                const Divider(height: 20),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text('Discord Rich Presence (Linux IPC)'),
                  value: _discordRpc,
                  onChanged: (v) {
                    setState(() => _discordRpc = v);
                    ref.read(backendProvider).setDiscordRpcEnabled(v);
                  },
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _CookiePasteDialog extends StatefulWidget {
  const _CookiePasteDialog();

  @override
  State<_CookiePasteDialog> createState() => _CookiePasteDialogState();
}

class _CookiePasteDialogState extends State<_CookiePasteDialog> {
  final _ctrl = TextEditingController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('Paste Google Cookie Header'),
      content: TextField(
        controller: _ctrl,
        maxLines: 4,
        decoration: const InputDecoration(
          hintText: 'SAPISID=...; SID=...; ...',
          border: OutlineInputBorder(),
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(_ctrl.text),
          child: const Text('Save'),
        ),
      ],
    );
  }
}

class _SectionCard extends StatelessWidget {
  const _SectionCard({required this.title, required this.child});

  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return FrostedSurface(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            title,
            style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 12),
          child,
        ],
      ),
    );
  }
}
