import 'dart:ui' as ui;
import 'package:material_ui/material_ui.dart';
import 'package:flutter/scheduler.dart';

class AppleMeshBackdrop extends StatefulWidget {
  const AppleMeshBackdrop({
    super.key,
    required this.palette,
    this.animate = true,
    this.child,
  });

  final List<Color> palette;
  final bool animate;
  final Widget? child;

  @override
  State<AppleMeshBackdrop> createState() => _AppleMeshBackdropState();
}

class _AppleMeshBackdropState extends State<AppleMeshBackdrop>
    with SingleTickerProviderStateMixin {
  ui.FragmentProgram? _program;
  ui.FragmentShader? _shader;
  late final Ticker _ticker;
  final ValueNotifier<double> _elapsedSeconds = ValueNotifier<double>(0.0);
  double _accumulatedSeconds = 0.0;
  double _runStartSeconds = 0.0;

  @override
  void initState() {
    super.initState();
    _loadShader();
    _ticker = createTicker((elapsed) {
      if (!widget.animate) return;
      final secs = elapsed.inMilliseconds / 1000.0;
      if (_runStartSeconds == 0.0) {
        _runStartSeconds = secs;
      }
      _elapsedSeconds.value =
          _accumulatedSeconds + (secs - _runStartSeconds).clamp(0.0, 1e6);
    });
    if (widget.animate) {
      _ticker.start();
    }
  }

  Future<void> _loadShader() async {
    try {
      final prog =
          await ui.FragmentProgram.fromAsset('shaders/mesh_backdrop.frag');
      final shader = prog.fragmentShader();
      if (mounted) {
        setState(() {
          _program = prog;
          _shader = shader;
        });
      } else {
        shader.dispose();
      }
    } catch (_) {
      // Fallback gradient handles headless widget tests or unsupported GPUs cleanly.
    }
  }

  @override
  void didUpdateWidget(covariant AppleMeshBackdrop oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.animate && !_ticker.isActive) {
      _runStartSeconds = 0.0;
      _ticker.start();
    } else if (!widget.animate && _ticker.isActive) {
      _accumulatedSeconds = _elapsedSeconds.value;
      _ticker.stop();
    }
  }

  @override
  void dispose() {
    _ticker.dispose();
    _shader?.dispose();
    _elapsedSeconds.dispose();
    super.dispose();
  }

  List<Color> get _colors {
    const defaults = [
      Color(0xFF7A1C3C),
      Color(0xFF282058),
      Color(0xFF143C54),
      Color(0xFF421C4A),
    ];
    return List<Color>.generate(
      4,
      (i) => i < widget.palette.length ? widget.palette[i] : defaults[i],
    );
  }

  @override
  Widget build(BuildContext context) {
    final cols = _colors;
    final shader = _program != null ? _shader : null;

    return Stack(
      fit: StackFit.expand,
      children: [
        if (shader != null)
          CustomPaint(
            painter: _MeshShaderPainter(
              shader: shader,
              elapsedNotifier: _elapsedSeconds,
              colors: cols,
            ),
          )
        else
          DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topLeft,
                end: Alignment.bottomRight,
                colors: [
                  cols[0].withValues(alpha: 0.9),
                  cols[1].withValues(alpha: 0.9),
                  cols[2].withValues(alpha: 0.95),
                  cols[3].withValues(alpha: 0.95),
                ],
              ),
            ),
          ),
        if (widget.child != null) widget.child!,
      ],
    );
  }
}

class _MeshShaderPainter extends CustomPainter {
  _MeshShaderPainter({
    required this.shader,
    required this.elapsedNotifier,
    required this.colors,
  }) : super(repaint: elapsedNotifier);

  final ui.FragmentShader shader;
  final ValueNotifier<double> elapsedNotifier;
  final List<Color> colors;

  @override
  void paint(Canvas canvas, Size size) {
    shader.setFloat(0, size.width);
    shader.setFloat(1, size.height);
    shader.setFloat(2, elapsedNotifier.value);

    var idx = 3;
    for (final c in colors) {
      shader.setFloat(idx++, c.r);
      shader.setFloat(idx++, c.g);
      shader.setFloat(idx++, c.b);
      shader.setFloat(idx++, c.a);
    }
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(covariant _MeshShaderPainter oldDelegate) {
    if (oldDelegate.shader != shader) return true;
    if (oldDelegate.colors.length != colors.length) return true;
    for (var i = 0; i < colors.length; i++) {
      if (oldDelegate.colors[i] != colors[i]) return true;
    }
    return false;
  }
}

class FrostedSurface extends StatelessWidget {
  const FrostedSurface({
    super.key,
    required this.child,
    this.borderRadius = const BorderRadius.all(Radius.circular(20)),
    this.sigma = 22,
    this.opacity = 0.28,
    this.padding,
  });

  final Widget child;
  final BorderRadius borderRadius;
  final double sigma;
  final double opacity;
  final EdgeInsetsGeometry? padding;

  @override
  Widget build(BuildContext context) {
    return ClipRRect(
      borderRadius: borderRadius,
      child: BackdropFilter(
        filter: ui.ImageFilter.blur(sigmaX: sigma, sigmaY: sigma),
        child: Container(
          padding: padding,
          decoration: BoxDecoration(
            color: Colors.black.withValues(alpha: opacity),
            borderRadius: borderRadius,
            border: Border.all(
              color: Colors.white.withValues(alpha: 0.14),
              width: 0.8,
            ),
          ),
          child: Material(
            type: MaterialType.transparency,
            borderRadius: borderRadius,
            child: child,
          ),
        ),
      ),
    );
  }
}
