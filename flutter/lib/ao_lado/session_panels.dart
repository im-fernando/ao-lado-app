import 'package:flutter/material.dart';

import 'colors.dart';
import 'session_frame.dart';

class SessionPanel extends StatelessWidget {
  const SessionPanel(
      {super.key, required this.title, this.subtitle, required this.children});
  final String title;
  final String? subtitle;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Material(
      color: c.surface,
      elevation: 8,
      borderRadius: BorderRadius.circular(16),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 460),
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(title,
                  style: TextStyle(
                      color: c.ink, fontSize: 18, fontWeight: FontWeight.w600)),
              if (subtitle != null)
                Text(subtitle!, style: TextStyle(color: c.muted, fontSize: 13)),
              const SizedBox(height: 12),
              ...children,
            ],
          ),
        ),
      ),
    );
  }
}

class PanelHeading extends StatelessWidget {
  const PanelHeading(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) => Padding(
        padding: const EdgeInsets.only(top: 16, bottom: 6),
        child: Text(text,
            style: TextStyle(
                color: AoLadoColors.of(context).ink,
                fontWeight: FontWeight.w600)),
      );
}

/// Liga e desliga. Quem manda é quem chama: `onChanged` nulo é "não pode agora".
class SwitchRow extends StatefulWidget {
  const SwitchRow(this.label,
      {super.key,
      this.icon,
      this.detail,
      required this.value,
      required this.onChanged});
  final String label;
  final IconData? icon;
  final String? detail;
  final bool value;
  final ValueChanged<bool>? onChanged;

  @override
  State<SwitchRow> createState() => _SwitchRowState();
}

class _SwitchRowState extends State<SwitchRow> {
  late bool _value = widget.value;

  @override
  void didUpdateWidget(SwitchRow old) {
    super.didUpdateWidget(old);
    if (old.value != widget.value) _value = widget.value;
  }

  void _change(bool v) {
    setState(() => _value = v);
    widget.onChanged!(v);
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final enabled = widget.onChanged != null;
    return MergeSemantics(
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: enabled ? () => _change(!_value) : null,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Row(children: [
            if (widget.icon != null) ...[
              Icon(widget.icon, size: 20, color: c.muted),
              const SizedBox(width: 12),
            ],
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(widget.label,
                      style: TextStyle(
                          color: enabled ? c.ink : c.muted, fontSize: 15)),
                  if (widget.detail != null)
                    Text(widget.detail!,
                        style: TextStyle(color: c.muted, fontSize: 13)),
                ],
              ),
            ),
            Switch(
              value: _value,
              onChanged: enabled ? _change : null,
              activeColor: c.onHere,
              activeTrackColor: c.here,
            ),
          ]),
        ),
      ),
    );
  }
}

class ChoiceRow extends StatelessWidget {
  const ChoiceRow(this.label,
      {super.key, this.detail, required this.selected, required this.onTap});
  final String label;
  final String? detail;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Semantics(
        inMutuallyExclusiveGroup: true,
        checked: selected,
        child: Material(
          color: selected ? c.hereSoft : Colors.transparent,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(10),
            side: BorderSide(color: selected ? c.here : c.line),
          ),
          child: InkWell(
            borderRadius: BorderRadius.circular(10),
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
              child: Row(children: [
                Icon(
                    selected
                        ? Icons.radio_button_checked
                        : Icons.radio_button_off,
                    size: 20,
                    color: selected ? c.here : c.muted),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(label, style: TextStyle(color: c.ink, fontSize: 15)),
                      if (detail != null)
                        Text(detail!,
                            style: TextStyle(color: c.muted, fontSize: 13)),
                    ],
                  ),
                ),
              ]),
            ),
          ),
        ),
      ),
    );
  }
}

/// Um grupo de opções que lê e grava o próprio valor.
class ChoiceGroup<T> extends StatefulWidget {
  const ChoiceGroup(
      {super.key,
      required this.load,
      required this.save,
      required this.options});
  final Future<T?> Function() load;
  final Future<void> Function(T value) save;
  final List<(T value, String label, String? detail)> options;

  @override
  State<ChoiceGroup<T>> createState() => _ChoiceGroupState<T>();
}

class _ChoiceGroupState<T> extends State<ChoiceGroup<T>> {
  T? _value;

  @override
  void initState() {
    super.initState();
    widget.load().then((v) {
      if (mounted) setState(() => _value = v);
    });
  }

  @override
  Widget build(BuildContext context) => Column(children: [
        for (final (value, label, detail) in widget.options)
          ChoiceRow(label, detail: detail, selected: _value == value,
              onTap: () {
            setState(() => _value = value);
            widget.save(value);
          }),
      ]);
}

class ActionRow extends StatelessWidget {
  const ActionRow(this.label,
      {super.key, required this.icon, this.detail, required this.onTap});
  final String label;
  final IconData icon;
  final String? detail;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: onTap == null
          ? null
          : () {
              PanelScope.closeOf(context);
              onTap!();
            },
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 9),
        child: Row(children: [
          Icon(icon, size: 20, color: c.muted),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(label,
                    style: TextStyle(
                        color: onTap == null ? c.muted : c.ink, fontSize: 15)),
                if (detail != null)
                  Text(detail!, style: TextStyle(color: c.muted, fontSize: 13)),
              ],
            ),
          ),
        ]),
      ),
    );
  }
}

/// Os monitores de lá, na posição em que estão na mesa.
class MonitorMap extends StatelessWidget {
  const MonitorMap(
      {super.key,
      required this.monitors,
      required this.current,
      required this.onTap});
  final List<Rect> monitors;

  /// Nulo = todos de uma vez.
  final int? current;
  final ValueChanged<int> onTap;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    if (monitors.isEmpty) return const SizedBox();
    final all = monitors.reduce((a, b) => a.expandToInclude(b));
    return LayoutBuilder(builder: (_, box) {
      final byWidth = box.maxWidth / all.width;
      final scale = byWidth * all.height > 150 ? 150 / all.height : byWidth;
      return SizedBox(
        height: all.height * scale,
        child: Stack(children: [
          for (final (i, m) in monitors.indexed)
            Positioned(
              left: (m.left - all.left) * scale,
              top: (m.top - all.top) * scale,
              width: m.width * scale,
              height: m.height * scale,
              child: Padding(
                padding: const EdgeInsets.all(2),
                child: Semantics(
                  button: true,
                  label: 'Monitor ${i + 1}',
                  selected: current == null || current == i,
                  excludeSemantics: true,
                  child: Material(
                    color: current == null || current == i
                        ? AoLadoColors.there
                        : c.sunken,
                    borderRadius: BorderRadius.circular(8),
                    child: InkWell(
                      borderRadius: BorderRadius.circular(8),
                      onTap: () => onTap(i),
                      child: Center(
                        child: Text('${i + 1}',
                            style: TextStyle(
                                color: current == null || current == i
                                    ? AoLadoColors.onThere
                                    : c.ink,
                                fontSize: 20,
                                fontWeight: FontWeight.w700)),
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ]),
      );
    });
  }
}

/// A maior resolução de lá que cabe inteira no monitor daqui.
(int, int)? bestResolution(List<(int, int)> available, int width, int height) {
  (int, int)? best;
  for (final r in available) {
    if (r.$1 > width || r.$2 > height) continue;
    if (best == null || r.$1 * r.$2 > best.$1 * best.$2) best = r;
  }
  return best;
}

/// "Conexão boa" em vez de milissegundos.
String connectionQuality(int? delayMs) => switch (delayMs) {
      null => 'Medindo a conexão',
      < 100 => 'Conexão boa',
      < 250 => 'Conexão razoável',
      _ => 'Conexão lenta',
    };

String elapsed(Duration d) {
  String two(int n) => n.toString().padLeft(2, '0');
  return '${two(d.inHours)}:${two(d.inMinutes % 60)}:${two(d.inSeconds % 60)}';
}
