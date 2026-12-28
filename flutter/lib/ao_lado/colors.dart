import 'package:flutter/material.dart';

/// Os tokens do Figma. Cor é lado, não enfeite: verde é este lado e a organização, amarelo é o
/// computador do outro. Papel e estado não ganham cor própria: usam ícone e palavra.
class AoLadoColors {
  const AoLadoColors._({
    required this.surface,
    required this.sunken,
    required this.ink,
    required this.muted,
    required this.line,
    required this.here,
    required this.onHere,
    required this.danger,
    required this.dangerSoft,
  });

  final Color surface, sunken, ink, muted, line, here, onHere, danger;
  final Color dangerSoft;
  static const there = Color(0xFFF5B52E);

  static const _light = AoLadoColors._(
    surface: Color(0xFFFFFFFF),
    sunken: Color(0xFFE4EBE9),
    ink: Color(0xFF13201D),
    muted: Color(0xFF566762),
    line: Color(0xFFCDD8D5),
    here: Color(0xFF0F5B4C),
    onHere: Color(0xFFFFFFFF),
    danger: Color(0xFFBF2F2A),
    dangerSoft: Color(0xFFFBE3E0),
  );

  static const _dark = AoLadoColors._(
    surface: Color(0xFF13201D),
    sunken: Color(0xFF1F302C),
    ink: Color(0xFFF1F5F4),
    muted: Color(0xFFA5B5B1),
    line: Color(0xFF2E423D),
    here: Color(0xFF7FD1BB),
    onHere: Color(0xFF0B2A24),
    danger: Color(0xFFFF9C92),
    dangerSoft: Color(0xFF45150F),
  );

  static AoLadoColors of(BuildContext context) =>
      Theme.of(context).brightness == Brightness.dark ? _dark : _light;
}
