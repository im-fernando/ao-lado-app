import 'package:flutter/material.dart';

import 'colors.dart';

class PrimaryButton extends StatelessWidget {
  const PrimaryButton(this.label,
      {super.key, this.onPressed, this.busy = false});
  final String label;
  final VoidCallback? onPressed;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return FilledButton(
      onPressed: busy ? null : onPressed,
      style: FilledButton.styleFrom(
        backgroundColor: c.here,
        foregroundColor: c.onHere,
        disabledBackgroundColor: c.sunken,
        disabledForegroundColor: c.muted,
        minimumSize: const Size(44, 44),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      child: Text(label, style: const TextStyle(fontWeight: FontWeight.w600)),
    );
  }
}

class Notice extends StatelessWidget {
  const Notice(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Semantics(
      liveRegion: true,
      child: Container(
        width: double.infinity,
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
            color: c.dangerSoft, borderRadius: BorderRadius.circular(10)),
        child: Text(text, style: TextStyle(color: c.danger)),
      ),
    );
  }
}

class LabeledField extends StatelessWidget {
  const LabeledField({
    super.key,
    required this.label,
    required this.controller,
    this.hint,
    this.secret = false,
    this.autofocus = false,
    this.keyboard,
    this.onSubmitted,
    this.onChanged,
  });
  final String label;
  final TextEditingController controller;
  final String? hint;
  final bool secret, autofocus;
  final TextInputType? keyboard;
  final VoidCallback? onSubmitted;
  final ValueChanged<String>? onChanged;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    OutlineInputBorder border(Color color, double width) => OutlineInputBorder(
        borderRadius: BorderRadius.circular(10),
        borderSide: BorderSide(color: color, width: width));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ExcludeSemantics(
            child: Text(label,
                style: TextStyle(color: c.ink, fontWeight: FontWeight.w600))),
        const SizedBox(height: 6),
        Semantics(
          label: label,
          child: TextField(
            controller: controller,
            obscureText: secret,
            autocorrect: !secret,
            enableSuggestions: !secret,
            autofocus: autofocus,
            keyboardType: keyboard,
            onChanged: onChanged,
            onSubmitted: (_) => onSubmitted?.call(),
            style: TextStyle(color: c.ink),
            decoration: InputDecoration(
              hintText: hint,
              hintStyle: TextStyle(color: c.muted),
              filled: true,
              fillColor: c.surface,
              isDense: true,
              contentPadding:
                  const EdgeInsets.symmetric(horizontal: 12, vertical: 14),
              enabledBorder: border(c.line, 1),
              focusedBorder: border(c.here, 2),
            ),
          ),
        ),
      ],
    );
  }
}

class QuietButton extends StatelessWidget {
  const QuietButton(this.label,
      {super.key, required this.icon, this.onPressed});
  final String label;
  final IconData icon;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return TextButton.icon(
      onPressed: onPressed,
      icon: Icon(icon, size: 18, color: c.here),
      label: Text(label,
          style: TextStyle(color: c.here, fontWeight: FontWeight.w600)),
    );
  }
}
