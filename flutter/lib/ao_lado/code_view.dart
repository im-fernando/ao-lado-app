import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'colors.dart';
import 'widgets.dart';

class RecentPeer {
  const RecentPeer(
      {required this.code,
      required this.name,
      required this.system,
      required this.online});
  final String code, name, system;
  final bool online;
}

/// Entrar num computador que não é da equipe: a pessoa dita o código.
class CodeView extends StatefulWidget {
  const CodeView({
    super.key,
    required this.code,
    required this.focus,
    this.formatters,
    required this.recent,
    required this.onEnter,
    required this.onAsk,
    required this.onForget,
    this.status,
  });

  /// Quem digita vê em grupos de três; quem lê recebe só o código.
  final TextEditingController code;
  final FocusNode focus;
  final List<TextInputFormatter>? formatters;
  final List<RecentPeer> recent;
  final void Function(String code, {required bool files}) onEnter;

  /// Sem senha: espera a pessoa de lá aceitar.
  final ValueChanged<String> onAsk;
  final ValueChanged<String> onForget;
  final Widget? status;

  @override
  State<CodeView> createState() => _CodeViewState();
}

class _CodeViewState extends State<CodeView> {
  String? _error;

  String get _code => widget.code.text.replaceAll(RegExp(r'\s'), '');

  void _with(ValueChanged<String> go) {
    if (_code.isEmpty) {
      setState(() => _error = 'Digite o código que a pessoa ditou.');
      widget.focus.requestFocus();
      return;
    }
    setState(() => _error = null);
    go(_code);
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Column(children: [
      Expanded(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(24, 20, 24, 24),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Entrar por código',
                  style: TextStyle(
                      color: c.ink, fontSize: 24, fontWeight: FontWeight.w700)),
              const SizedBox(height: 16),
              _card(c),
              const SizedBox(height: 24),
              Text('Recentes',
                  style: TextStyle(
                      color: c.ink, fontSize: 18, fontWeight: FontWeight.w600)),
              const SizedBox(height: 10),
              if (widget.recent.isEmpty)
                Text('Quem você acessar por código aparece aqui.',
                    style: TextStyle(color: c.muted))
              else
                _list(c),
            ],
          ),
        ),
      ),
      if (widget.status != null)
        Container(
          width: double.infinity,
          padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 10),
          decoration: BoxDecoration(
              color: c.surface, border: Border(top: BorderSide(color: c.line))),
          child: widget.status,
        ),
    ]);
  }

  Widget _card(AoLadoColors c) => Container(
        padding: const EdgeInsets.all(20),
        decoration: BoxDecoration(
            color: c.thereSoft, borderRadius: BorderRadius.circular(16)),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text('Outro computador',
                style: TextStyle(
                    color: c.ink, fontSize: 18, fontWeight: FontWeight.w600)),
            const SizedBox(height: 2),
            Text('Digite o código que a pessoa ditou.',
                style: TextStyle(color: c.thereInk)),
            const SizedBox(height: 14),
            LayoutBuilder(builder: (context, box) {
              final field = Semantics(
                label: 'Código do outro computador',
                child: TextField(
                  controller: widget.code,
                  focusNode: widget.focus,
                  inputFormatters: widget.formatters,
                  autocorrect: false,
                  enableSuggestions: false,
                  onChanged: (_) {
                    if (_error != null) setState(() => _error = null);
                  },
                  onSubmitted: (_) =>
                      _with((code) => widget.onEnter(code, files: false)),
                  style: TextStyle(
                      color: c.ink, fontFamily: 'AtkinsonMono', fontSize: 20),
                  decoration: InputDecoration(
                    hintText: '000 000 000',
                    hintStyle: TextStyle(
                        color: c.muted.withOpacity(0.6),
                        fontFamily: 'AtkinsonMono',
                        fontSize: 20),
                    prefixIcon: Icon(Icons.desktop_windows_outlined,
                        size: 20, color: c.muted),
                  ),
                ),
              );
              final enter = ThereButton('Entrar',
                  icon: Icons.arrow_forward,
                  onPressed: () =>
                      _with((code) => widget.onEnter(code, files: false)));
              return box.maxWidth < 420
                  ? Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [field, const SizedBox(height: 10), enter])
                  : Row(children: [
                      Expanded(child: field),
                      const SizedBox(width: 10),
                      enter,
                    ]);
            }),
            if (_error != null)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Semantics(
                    liveRegion: true,
                    child: Text(_error!, style: TextStyle(color: c.danger))),
              ),
            const SizedBox(height: 8),
            Wrap(spacing: 4, children: [
              _also(c, 'Pedir para aceitarem lá', Icons.how_to_reg_outlined,
                  () => _with(widget.onAsk)),
              _also(c, 'Só arquivos', Icons.folder_outlined,
                  () => _with((code) => widget.onEnter(code, files: true))),
            ]),
          ],
        ),
      );

  Widget _also(
          AoLadoColors c, String label, IconData icon, VoidCallback onTap) =>
      TextButton.icon(
        onPressed: onTap,
        style: TextButton.styleFrom(foregroundColor: c.thereInk),
        icon: Icon(icon, size: 18),
        label: Text(label),
      );

  Widget _list(AoLadoColors c) => Container(
        clipBehavior: Clip.antiAlias,
        decoration: BoxDecoration(
          color: c.surface,
          border: Border.all(color: c.line),
          borderRadius: BorderRadius.circular(12),
        ),
        child: Column(children: [
          for (final (i, p) in widget.recent.indexed) ...[
            if (i > 0) Divider(height: 1, color: c.line),
            _row(c, p),
          ],
        ]),
      );

  Widget _row(AoLadoColors c, RecentPeer p) => Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
        child: Row(children: [
          Icon(Icons.desktop_windows_outlined, size: 20, color: c.muted),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(p.name.isEmpty ? p.code : p.name,
                    overflow: TextOverflow.ellipsis,
                    style:
                        TextStyle(color: c.ink, fontWeight: FontWeight.w600)),
                Text(
                    [
                      if (p.name.isNotEmpty) p.code,
                      if (p.system.isNotEmpty) p.system,
                      p.online ? 'ligado' : 'desligado ou sem internet',
                    ].join(' · '),
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(color: c.muted, fontSize: 13)),
              ],
            ),
          ),
          IconButton(
            tooltip: 'Tirar dos recentes',
            icon: Icon(Icons.close, size: 18, color: c.muted),
            onPressed: () => widget.onForget(p.code),
          ),
          IconButton(
            tooltip: 'Arquivos',
            icon: Icon(Icons.folder_outlined, size: 20, color: c.muted),
            onPressed: () => widget.onEnter(p.code, files: true),
          ),
          const SizedBox(width: 4),
          SecondaryButton('Entrar',
              onPressed: () => widget.onEnter(p.code, files: false)),
        ]),
      );
}
