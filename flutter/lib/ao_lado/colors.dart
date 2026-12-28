import 'package:flutter/material.dart';

/// Os tokens do Figma. Cor é lado, não enfeite: verde é este lado e a organização, amarelo é o
/// computador do outro. Papel e estado não ganham cor própria: usam ícone e palavra.
class AoLadoColors {
  const AoLadoColors._({
    required this.app,
    required this.surface,
    required this.sunken,
    required this.ink,
    required this.muted,
    required this.line,
    required this.here,
    required this.onHere,
    required this.hereSoft,
    required this.thereSoft,
    required this.thereInk,
    required this.danger,
    required this.dangerSoft,
  });

  final Color app, surface, sunken, ink, muted, line, here, onHere, hereSoft;
  final Color thereSoft, thereInk, danger, dangerSoft;
  static const there = Color(0xFFF5B52E);
  static const onThere = Color(0xFF3A2A06);

  static const _light = AoLadoColors._(
    app: Color(0xFFF1F5F4),
    surface: Color(0xFFFFFFFF),
    sunken: Color(0xFFE4EBE9),
    ink: Color(0xFF13201D),
    muted: Color(0xFF566762),
    line: Color(0xFFCDD8D5),
    here: Color(0xFF0F5B4C),
    onHere: Color(0xFFFFFFFF),
    hereSoft: Color(0xFFD5EDE5),
    thereSoft: Color(0xFFFFF0CC),
    thereInk: Color(0xFF6B4700),
    danger: Color(0xFFBF2F2A),
    dangerSoft: Color(0xFFFBE3E0),
  );

  static const _dark = AoLadoColors._(
    app: Color(0xFF0C1614),
    surface: Color(0xFF13201D),
    sunken: Color(0xFF1F302C),
    ink: Color(0xFFF1F5F4),
    muted: Color(0xFFA5B5B1),
    line: Color(0xFF2E423D),
    here: Color(0xFF7FD1BB),
    onHere: Color(0xFF0B2A24),
    hereSoft: Color(0xFF12392F),
    thereSoft: Color(0xFF3A2A06),
    thereInk: there,
    danger: Color(0xFFFF9C92),
    dangerSoft: Color(0xFF45150F),
  );

  /// O trilho da chave ligada, onde a bolinha é branca nos dois modos.
  Color get hereTrack => const Color(0xFF17806B);

  static AoLadoColors of(BuildContext context) =>
      byBrightness(Theme.of(context).brightness);

  static AoLadoColors byBrightness(Brightness brightness) =>
      brightness == Brightness.dark ? _dark : _light;
}
