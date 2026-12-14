import 'package:betterytm/app/shell.dart';
import 'package:betterytm/src/rust/api/core.dart' as rust_api;
import 'package:betterytm/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  String? initError;
  try {
    await RustLib.init();
    final dir = await getApplicationSupportDirectory();
    await rust_api.initCore(dataDir: dir.path);
  } catch (e) {
    initError = e.toString();
  }

  runApp(
    ProviderScope(
      child: BetterYtmApp(initError: initError),
    ),
  );
}

class BetterYtmApp extends StatelessWidget {
  const BetterYtmApp({super.key, this.initError});

  final String? initError;

  @override
  Widget build(BuildContext context) {
    final theme = ThemeData(
      brightness: Brightness.dark,
      useMaterial3: true,
      colorScheme: ColorScheme.fromSeed(
        seedColor: const Color(0xFFFA243C),
        brightness: Brightness.dark,
      ),
      scaffoldBackgroundColor: const Color(0xFF0A0A0E),
    );

    return MaterialApp(
      title: 'BetterYTM',
      debugShowCheckedModeBanner: false,
      theme: theme,
      home: initError != null
          ? _CoreInitErrorScreen(message: initError!)
          : const BetterYtmAppShell(),
    );
  }
}

class _CoreInitErrorScreen extends StatelessWidget {
  const _CoreInitErrorScreen({required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Text(
            'BetterYTM Core initialization failed:\n$message',
            textAlign: TextAlign.center,
            style: const TextStyle(color: Colors.redAccent),
          ),
        ),
      ),
    );
  }
}
