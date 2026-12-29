import 'package:flutter/material.dart';

import 'colors.dart';

/// Veste o tema do RustDesk: o que ainda é tela dele (avisos, menus, campos) sai com as nossas
/// cores, o nosso raio e a nossa altura de botão.
ThemeData aoLadoTheme(ThemeData base) {
  final c = AoLadoColors.byBrightness(base.brightness);
  final radius = BorderRadius.circular(10);
  final shape = RoundedRectangleBorder(borderRadius: radius);
  const label = TextStyle(
      fontFamily: 'Atkinson', fontWeight: FontWeight.w600, fontSize: 14);
  OutlineInputBorder border(Color color, [double width = 1]) =>
      OutlineInputBorder(
          borderRadius: radius,
          borderSide: BorderSide(color: color, width: width));
  MaterialStateProperty<Color?> when(Color on, Color off, Color disabled) =>
      MaterialStateProperty.resolveWith(
          (s) => s.contains(MaterialState.disabled)
              ? disabled
              : s.contains(MaterialState.selected)
                  ? on
                  : off);

  return base.copyWith(
    scaffoldBackgroundColor: c.surface,
    dialogBackgroundColor: c.surface,
    canvasColor: c.surface,
    cardColor: c.app,
    hoverColor: c.sunken,
    focusColor: c.sunken,
    dividerColor: c.line,
    hintColor: c.muted,
    disabledColor: c.muted,
    colorScheme: base.colorScheme.copyWith(
      primary: c.here,
      onPrimary: c.onHere,
      secondary: c.here,
      onSecondary: c.onHere,
      surface: c.surface,
      onSurface: c.ink,
      background: c.app,
      onBackground: c.ink,
      error: c.danger,
    ),
    dialogTheme: DialogTheme(
      backgroundColor: c.surface,
      surfaceTintColor: Colors.transparent,
      elevation: 16,
      shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: BorderSide(color: c.line)),
      titleTextStyle: TextStyle(
          fontFamily: 'Atkinson',
          color: c.ink,
          fontSize: 20,
          fontWeight: FontWeight.w700),
      contentTextStyle:
          TextStyle(fontFamily: 'Atkinson', color: c.ink, fontSize: 14),
    ),
    textTheme: base.textTheme.apply(bodyColor: c.ink, displayColor: c.ink),
    iconTheme: base.iconTheme.copyWith(color: c.muted),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: c.surface,
      hoverColor: Colors.transparent,
      isDense: true,
      contentPadding: const EdgeInsets.symmetric(horizontal: 12, vertical: 12),
      hintStyle: TextStyle(color: c.muted),
      labelStyle: TextStyle(color: c.muted),
      floatingLabelStyle: TextStyle(color: c.here),
      border: border(c.line),
      enabledBorder: border(c.line),
      disabledBorder: border(c.line),
      focusedBorder: border(c.here, 2),
      errorBorder: border(c.danger),
      focusedErrorBorder: border(c.danger, 2),
    ),
    filledButtonTheme:
        FilledButtonThemeData(style: FilledButton.styleFrom(textStyle: label)),
    elevatedButtonTheme: ElevatedButtonThemeData(
      style: ElevatedButton.styleFrom(
        elevation: 0,
        backgroundColor: c.here,
        foregroundColor: c.onHere,
        disabledBackgroundColor: c.sunken,
        disabledForegroundColor: c.muted,
        minimumSize: const Size(64, 40),
        padding: const EdgeInsets.symmetric(horizontal: 16),
        textStyle: label,
        shape: shape,
      ),
    ),
    outlinedButtonTheme: OutlinedButtonThemeData(
      style: OutlinedButton.styleFrom(
        backgroundColor: c.surface,
        foregroundColor: c.ink,
        disabledForegroundColor: c.muted,
        side: BorderSide(color: c.line),
        minimumSize: const Size(64, 40),
        padding: const EdgeInsets.symmetric(horizontal: 16),
        textStyle: label,
        shape: shape,
      ),
    ),
    textButtonTheme: TextButtonThemeData(
      style: TextButton.styleFrom(
        foregroundColor: c.here,
        disabledForegroundColor: c.muted,
        textStyle: label,
        shape: shape,
      ),
    ),
    switchTheme: base.switchTheme.copyWith(
      thumbColor: when(Colors.white, Colors.white, c.line),
      trackColor: when(c.hereTrack, c.muted.withOpacity(0.5), c.sunken),
    ),
    checkboxTheme: base.checkboxTheme.copyWith(
      fillColor: when(c.here, Colors.transparent, c.line),
      checkColor: MaterialStatePropertyAll(c.onHere),
      side: BorderSide(color: c.muted, width: 1.5),
    ),
    radioTheme:
        base.radioTheme.copyWith(fillColor: when(c.here, c.muted, c.line)),
    progressIndicatorTheme:
        ProgressIndicatorThemeData(color: c.here, linearTrackColor: c.sunken),
    tooltipTheme: base.tooltipTheme.copyWith(
      decoration: BoxDecoration(
          color: const Color(0xFF13201D),
          borderRadius: BorderRadius.circular(6),
          border: Border.all(color: const Color(0xFF2E423D))),
      textStyle: const TextStyle(
          fontFamily: 'Atkinson', color: Color(0xFFF1F5F4), fontSize: 13),
    ),
    popupMenuTheme: PopupMenuThemeData(
      color: c.surface,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
          borderRadius: radius, side: BorderSide(color: c.line)),
      textStyle: TextStyle(fontFamily: 'Atkinson', color: c.ink, fontSize: 14),
    ),
  );
}
