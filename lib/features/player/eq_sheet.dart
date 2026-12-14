import 'package:betterytm/app/backdrop.dart';
import 'package:betterytm/app/providers.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class EqAndAudioSheet extends ConsumerStatefulWidget {
  const EqAndAudioSheet({super.key});

  @override
  ConsumerState<EqAndAudioSheet> createState() => _EqAndAudioSheetState();
}

class _EqAndAudioSheetState extends ConsumerState<EqAndAudioSheet> {
  static const _bandLabels = [
    '31',
    '62',
    '125',
    '250',
    '500',
    '1k',
    '2k',
    '4k',
    '8k',
    '16k',
  ];

  static const Map<String, List<double>> _presets = {
    'Flat': [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    'Bass Boost': [6, 5, 4, 2, 0, 0, 0, 1, 2, 2],
    'Vocal': [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1],
    'Rock': [4, 3, 1, -1, -2, 0, 2, 3, 4, 4],
    'Electronic': [5, 4, 2, 0, -1, 1, 2, 3, 4, 5],
  };

  bool _hydrated = false;
  bool _eqEnabled = false;
  List<double> _bandsDb = List<double>.filled(10, 0.0);
  double _crossfadeSec = 0.0;
  bool _automix = false;
  List<rust_api.AudioDeviceDto> _devices = const [];
  String? _selectedDevice;

  @override
  void initState() {
    super.initState();
    _loadDevices();
  }

  Future<void> _loadDevices() async {
    try {
      final raw = await ref.read(backendProvider).listAudioDevices();
      final seen = <String>{};
      final deduped = <rust_api.AudioDeviceDto>[];
      for (final d in raw) {
        if (seen.add(d.name)) {
          deduped.add(d);
        }
      }
      if (mounted) {
        setState(() {
          _devices = deduped;
          if (_selectedDevice != null && !seen.contains(_selectedDevice)) {
            _selectedDevice = null;
          }
        });
      }
    } catch (_) {}
  }

  void _syncInitial(rust_api.PlaybackStateDto? snap) {
    if (_hydrated || snap == null) return;
    _hydrated = true;
    _eqEnabled = snap.eqEnabled;
    if (snap.eqBandsDb.length == 10) {
      _bandsDb = snap.eqBandsDb.map((e) => e.toDouble()).toList();
    }
    _crossfadeSec = snap.crossfadeSeconds.clamp(0.0, 12.0);
    _automix = snap.automixEnabled;
    _selectedDevice = snap.activeDevice;
  }

  @override
  Widget build(BuildContext context) {
    final snap = ref.watch(playbackStateProvider).valueOrNull;
    _syncInitial(snap);
    final backend = ref.read(backendProvider);
    final spectrum = snap?.spectrumBands ?? List<double>.filled(16, 0.0);
    final effectiveSelected =
        _devices.any((d) => d.name == _selectedDevice) ? _selectedDevice : null;

    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 20),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  const Text(
                    'Audio Engine & 10-Band EQ',
                    style: TextStyle(fontSize: 19, fontWeight: FontWeight.w700),
                  ),
                  const Spacer(),
                  Switch(
                    value: _eqEnabled,
                    onChanged: (val) {
                      setState(() => _eqEnabled = val);
                      backend.setEq(val, _bandsDb);
                    },
                  ),
                ],
              ),
              const SizedBox(height: 8),
              FrostedSurface(
                borderRadius: BorderRadius.circular(14),
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const Text(
                      '16-Band Spectrum',
                      style: TextStyle(fontSize: 12, color: Colors.white60),
                    ),
                    const SizedBox(height: 8),
                    SizedBox(
                      height: 52,
                      child: Row(
                        crossAxisAlignment: CrossAxisAlignment.end,
                        children: [
                          for (var i = 0; i < 16; i++)
                            Expanded(
                              child: Padding(
                                padding:
                                    const EdgeInsets.symmetric(horizontal: 2),
                                child: FractionallySizedBox(
                                  heightFactor: i < spectrum.length
                                      ? spectrum[i].clamp(0.08, 1.0)
                                      : 0.08,
                                  alignment: Alignment.bottomCenter,
                                  child: DecoratedBox(
                                    decoration: BoxDecoration(
                                      color: const Color(0xFFFA243C)
                                          .withValues(alpha: 0.85),
                                      borderRadius: BorderRadius.circular(4),
                                    ),
                                  ),
                                ),
                              ),
                            ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 12),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: _presets.entries.map((entry) {
                  return ActionChip(
                    label: Text(entry.key),
                    onPressed: () {
                      setState(() {
                        _eqEnabled = true;
                        _bandsDb = List<double>.from(entry.value);
                      });
                      backend.setEq(true, _bandsDb);
                    },
                  );
                }).toList(),
              ),
              const SizedBox(height: 12),
              SizedBox(
                height: 190,
                child: Row(
                  children: [
                    for (var i = 0; i < 10; i++)
                      Expanded(
                        child: Column(
                          children: [
                            Text(
                              '${_bandsDb[i].toStringAsFixed(0)}dB',
                              style: const TextStyle(
                                fontSize: 10,
                                color: Colors.white60,
                              ),
                            ),
                            Expanded(
                              child: RotatedBox(
                                quarterTurns: 3,
                                child: Slider(
                                  min: -12,
                                  max: 12,
                                  value: _bandsDb[i].clamp(-12.0, 12.0),
                                  onChanged: (v) {
                                    setState(() => _bandsDb[i] = v);
                                  },
                                  onChangeEnd: (_) {
                                    backend.setEq(_eqEnabled, _bandsDb);
                                  },
                                ),
                              ),
                            ),
                            Text(
                              _bandLabels[i],
                              style: const TextStyle(
                                fontSize: 11,
                                color: Colors.white70,
                              ),
                            ),
                          ],
                        ),
                      ),
                  ],
                ),
              ),
              const Divider(height: 24),
              Row(
                children: [
                  const Text('Crossfade Duration'),
                  const Spacer(),
                  Text(
                    '${_crossfadeSec.toStringAsFixed(1)} s',
                    style: const TextStyle(color: Colors.white70),
                  ),
                ],
              ),
              Slider(
                min: 0,
                max: 12,
                divisions: 24,
                value: _crossfadeSec.clamp(0.0, 12.0),
                onChanged: (v) => setState(() => _crossfadeSec = v),
                onChangeEnd: (v) => backend.setCrossfade(v),
              ),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('Automix Beat-Sync & Transition'),
                subtitle: const Text(
                  'WSOLA tempo alignment & vocal-aware crossover',
                  style: TextStyle(fontSize: 12, color: Colors.white60),
                ),
                value: _automix,
                onChanged: (val) {
                  setState(() => _automix = val);
                  backend.setAutomix(val);
                },
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  const Text(
                    'Output Device',
                    style: TextStyle(fontWeight: FontWeight.w600),
                  ),
                  const Spacer(),
                  IconButton(
                    icon: const Icon(Icons.refresh_rounded, size: 18),
                    onPressed: _loadDevices,
                    tooltip: 'Refresh devices',
                  ),
                ],
              ),
              InputDecorator(
                decoration: const InputDecoration(
                  border: OutlineInputBorder(),
                  isDense: true,
                  contentPadding:
                      EdgeInsets.symmetric(horizontal: 12, vertical: 4),
                ),
                child: DropdownButtonHideUnderline(
                  child: DropdownButton<String?>(
                    isExpanded: true,
                    value: effectiveSelected,
                    items: [
                      const DropdownMenuItem<String?>(
                        value: null,
                        child: Text('System Default'),
                      ),
                      ..._devices.map(
                        (d) => DropdownMenuItem<String?>(
                          value: d.name,
                          child: Text(
                            '${d.name} (${d.sampleRate} Hz)',
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ),
                    ],
                    onChanged: (val) {
                      setState(() => _selectedDevice = val);
                      backend.setPreferredAudioDevice(val);
                    },
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
