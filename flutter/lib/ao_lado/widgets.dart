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

class SecondaryButton extends StatelessWidget {
  const SecondaryButton(this.label, {super.key, this.icon, this.onPressed});
  final String label;
  final IconData? icon;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return OutlinedButton(
      onPressed: onPressed,
      style: OutlinedButton.styleFrom(
        backgroundColor: c.surface,
        foregroundColor: c.ink,
        disabledForegroundColor: c.muted,
        side: BorderSide(color: c.line),
        minimumSize: const Size(44, 44),
        padding: const EdgeInsets.symmetric(horizontal: 14),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      child: _IconLabel(label, icon),
    );
  }
}

/// Tirar alguém, apagar: o que não se desfaz.
class DangerButton extends StatelessWidget {
  const DangerButton(this.label, {super.key, this.icon, this.onPressed});
  final String label;
  final IconData? icon;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) => FilledButton(
        onPressed: onPressed,
        style: FilledButton.styleFrom(
          backgroundColor: const Color(0xFFBF2F2A),
          foregroundColor: Colors.white,
          minimumSize: const Size(44, 44),
          shape:
              RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
        ),
        child: _IconLabel(label, icon),
      );
}

/// Ir para o outro lado: amarelo, porque amarelo é "lá".
class ThereButton extends StatelessWidget {
  const ThereButton(this.label, {super.key, this.icon, this.onPressed});
  final String label;
  final IconData? icon;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return FilledButton(
      onPressed: onPressed,
      style: FilledButton.styleFrom(
        backgroundColor: AoLadoColors.there,
        foregroundColor: AoLadoColors.onThere,
        disabledBackgroundColor: c.sunken,
        disabledForegroundColor: c.muted,
        minimumSize: const Size(44, 44),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      child: _IconLabel(label, icon),
    );
  }
}

class _IconLabel extends StatelessWidget {
  const _IconLabel(this.label, this.icon);
  final String label;
  final IconData? icon;

  @override
  Widget build(BuildContext context) => Row(
        mainAxisSize: MainAxisSize.min,
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          if (icon != null) ...[
            Icon(icon, size: 18),
            const SizedBox(width: 8),
          ],
          Flexible(
            child: Text(label,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(fontWeight: FontWeight.w600)),
          ),
        ],
      );
}

/// Um recado na barra lateral: instalar, atualizar, permissão.
class SideCard extends StatelessWidget {
  const SideCard(
      {super.key,
      this.title,
      required this.text,
      this.action,
      this.onAction,
      this.onClose});
  final String? title, action;
  final String text;
  final VoidCallback? onAction, onClose;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Container(
      margin: const EdgeInsets.fromLTRB(12, 8, 12, 12),
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
          color: c.hereSoft, borderRadius: BorderRadius.circular(12)),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (title != null || onClose != null)
            Row(children: [
              Expanded(
                child: Text(title ?? '',
                    style:
                        TextStyle(color: c.ink, fontWeight: FontWeight.w600)),
              ),
              if (onClose != null)
                InkWell(
                    onTap: onClose,
                    child: Icon(Icons.close, size: 18, color: c.muted)),
            ]),
          Text(text, style: TextStyle(color: c.ink, fontSize: 13)),
          if (action != null) ...[
            const SizedBox(height: 10),
            PrimaryButton(action!, onPressed: onAction),
          ],
        ],
      ),
    );
  }
}
