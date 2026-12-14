import 'dart:convert';
import 'package:betterytm/app/backdrop.dart';
import 'package:betterytm/app/providers.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class PartyScreen extends ConsumerStatefulWidget {
  const PartyScreen({super.key});

  @override
  ConsumerState<PartyScreen> createState() => _PartyScreenState();
}

class _PartyScreenState extends ConsumerState<PartyScreen> {
  final _serverCtrl =
      TextEditingController(text: 'https://party.bitchord.app');
  final _nameCtrl = TextEditingController(text: 'Listener');
  final _codeCtrl = TextEditingController();
  int _maxMembers = 5;
  bool _busy = false;

  @override
  void dispose() {
    _serverCtrl.dispose();
    _nameCtrl.dispose();
    _codeCtrl.dispose();
    super.dispose();
  }

  Future<void> _createParty() async {
    final server = _serverCtrl.text.trim();
    final name =
        _nameCtrl.text.trim().isEmpty ? 'Host' : _nameCtrl.text.trim();
    if (server.isEmpty) return;
    setState(() => _busy = true);
    try {
      await ref
          .read(partyControllerProvider.notifier)
          .createParty(server, name, _maxMembers);
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Create party failed: $e')),
        );
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _joinParty() async {
    final server = _serverCtrl.text.trim();
    final code = _codeCtrl.text.trim();
    final name =
        _nameCtrl.text.trim().isEmpty ? 'Guest' : _nameCtrl.text.trim();
    if (server.isEmpty || code.isEmpty) return;
    setState(() => _busy = true);
    try {
      await ref
          .read(partyControllerProvider.notifier)
          .joinParty(server, code, name);
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Join party failed: $e')),
        );
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _sendControl(Map<String, dynamic> payload) async {
    try {
      await ref.read(backendProvider).sendPartyControlJson(jsonEncode(payload));
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Party control error: $e')),
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final party = ref.watch(partyControllerProvider);
    final connected = party?.connected == true;

    return Padding(
      padding: const EdgeInsets.all(20),
      child: ListView(
        children: [
          const Text(
            'Listen Together',
            style: TextStyle(fontSize: 26, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 6),
          const Text(
            'Synced playback over bitchord.v1 WebSocket clock alignment',
            style: TextStyle(color: Colors.white60),
          ),
          const SizedBox(height: 20),
          if (!connected)
            FrostedSurface(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  TextField(
                    controller: _serverCtrl,
                    decoration: const InputDecoration(
                      labelText: 'Party Server URL',
                      helperText:
                          'Self-hostable bitchord.v1 HTTP/WebSocket endpoint',
                      border: OutlineInputBorder(),
                    ),
                  ),
                  const SizedBox(height: 12),
                  TextField(
                    controller: _nameCtrl,
                    decoration: const InputDecoration(
                      labelText: 'Display Name',
                      border: OutlineInputBorder(),
                    ),
                  ),
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      const Text('Max Members:'),
                      const SizedBox(width: 12),
                      DropdownButton<int>(
                        value: _maxMembers,
                        items: [2, 5, 8, 12]
                            .map((n) =>
                                DropdownMenuItem(value: n, child: Text('$n')))
                            .toList(),
                        onChanged: (v) {
                          if (v != null) setState(() => _maxMembers = v);
                        },
                      ),
                      const Spacer(),
                      FilledButton.icon(
                        onPressed: _busy ? null : _createParty,
                        icon: const Icon(Icons.add_circle_outline_rounded),
                        label: const Text('Create Party'),
                      ),
                    ],
                  ),
                  const Divider(height: 28),
                  Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: _codeCtrl,
                          textCapitalization: TextCapitalization.characters,
                          decoration: const InputDecoration(
                            labelText: '6-Character Room Code',
                            border: OutlineInputBorder(),
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      FilledButton.tonal(
                        onPressed: _busy ? null : _joinParty,
                        child: const Text('Join'),
                      ),
                    ],
                  ),
                ],
              ),
            )
          else
            FrostedSurface(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Text(
                        'Room ${party!.code}',
                        style: const TextStyle(
                          fontSize: 22,
                          fontWeight: FontWeight.w800,
                          letterSpacing: 1.4,
                        ),
                      ),
                      const SizedBox(width: 8),
                      IconButton(
                        icon: const Icon(Icons.copy_rounded, size: 18),
                        tooltip: 'Copy room code',
                        onPressed: () {
                          Clipboard.setData(ClipboardData(text: party.code));
                          ScaffoldMessenger.of(context).showSnackBar(
                            const SnackBar(content: Text('Room code copied')),
                          );
                        },
                      ),
                      const Spacer(),
                      Chip(label: Text('Offset ${party.clockOffsetMs} ms')),
                    ],
                  ),
                  if (party.lastActivity != null) ...[
                    const SizedBox(height: 6),
                    Text(
                      party.lastActivity!,
                      style:
                          const TextStyle(color: Colors.white70, fontSize: 13),
                    ),
                  ],
                  const SizedBox(height: 12),
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    leading: const Icon(Icons.music_note_rounded),
                    title: Text(
                      party.currentTrack?.title ?? 'No Track Active',
                    ),
                    subtitle: Text(
                      '${party.currentTrack?.artist ?? 'Idle'} • ${formatDurationMs(party.targetPlayheadMs.toInt())}',
                    ),
                    trailing: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        IconButton(
                          icon: const Icon(Icons.skip_previous_rounded),
                          onPressed: () => _sendControl(
                              {'type': 'control', 'action': 'previous'}),
                        ),
                        IconButton(
                          icon: Icon(
                            party.isPlaying
                                ? Icons.pause_rounded
                                : Icons.play_arrow_rounded,
                          ),
                          onPressed: () => _sendControl({
                            'type': 'control',
                            'action': party.isPlaying ? 'pause' : 'play',
                          }),
                        ),
                        IconButton(
                          icon: const Icon(Icons.skip_next_rounded),
                          onPressed: () => _sendControl(
                              {'type': 'control', 'action': 'next'}),
                        ),
                      ],
                    ),
                  ),
                  SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: const Text('Host-only Controls'),
                    value: party.hostOnlyControl,
                    onChanged: (v) => _sendControl({
                      'type': 'settings',
                      'hostOnlyControl': v,
                    }),
                  ),
                  const Divider(height: 20),
                  Text(
                    'Participants (${party.members.length}/${party.maxMembers})',
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  const SizedBox(height: 8),
                  for (final m in party.members)
                    ListTile(
                      dense: true,
                      contentPadding: EdgeInsets.zero,
                      leading: Icon(
                        m.isHost ? Icons.star_rounded : Icons.person_rounded,
                        color: m.isHost
                            ? const Color(0xFFFA243C)
                            : Colors.white70,
                      ),
                      title: Text(m.displayName),
                      trailing: Text(
                        m.connected ? 'Online' : 'Offline',
                        style: TextStyle(
                          fontSize: 12,
                          color:
                              m.connected ? Colors.greenAccent : Colors.white38,
                        ),
                      ),
                    ),
                  const SizedBox(height: 12),
                  Align(
                    alignment: Alignment.centerRight,
                    child: OutlinedButton.icon(
                      onPressed: () => ref
                          .read(partyControllerProvider.notifier)
                          .leaveParty(),
                      icon: const Icon(Icons.logout_rounded),
                      label: const Text('Leave Party'),
                    ),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}
