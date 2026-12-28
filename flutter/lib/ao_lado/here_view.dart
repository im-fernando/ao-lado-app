import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'client.dart';
import 'colors.dart';
import 'widgets.dart';

/// Este computador: o código para quem vai entrar aqui, e a entrada dele na equipe.
class HereView extends StatefulWidget {
  const HereView(
      {super.key,
      required this.client,
      required this.server,
      required this.code,
      required this.password,
      required this.onNewPassword});
  final AoLadoClient client;
  final String server;
  final ValueNotifier<TextEditingValue> code;
  final ValueNotifier<TextEditingValue> password;
  final VoidCallback onNewPassword;

  @override
  State<HereView> createState() => _HereViewState();
}

class _HereViewState extends State<HereView> {
  final _enrollment = TextEditingController();
  Here? _here;
  String? _error;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _enrollment.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final here = await widget.client.here();
      if (mounted) setState(() => _here = here);
    } on AoLadoError catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
  }

  Future<void> _register() async {
    if (_busy) return;
    if (_enrollment.text.trim().isEmpty) {
      setState(() => _error = 'Digite o código que o site mostrou.');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.client.register(widget.server, _enrollment.text);
      _enrollment.clear();
      await _load();
    } on AoLadoError catch (e) {
      if (mounted) setState(() => _error = e.message);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  void _copy(String text) {
    Clipboard.setData(ClipboardData(text: text));
    ScaffoldMessenger.maybeOf(context)
        ?.showSnackBar(const SnackBar(content: Text('Copiado')));
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final here = _here;
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(24, 20, 24, 24),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('Este computador',
              style: TextStyle(
                  color: c.ink, fontSize: 24, fontWeight: FontWeight.w700)),
          const SizedBox(height: 16),
          if (_error != null) ...[
            Notice(_error!),
            const SizedBox(height: 16),
          ],
          if (here != null && here.registered)
            _panel(c, 'Faz parte da equipe', [
              Text(
                  'Só entra quem tem acesso a ele no Ao Lado, com a própria conta. Código e senha avulsos não abrem mais.',
                  style: TextStyle(color: c.muted)),
            ]),
          if (here != null && !here.registered) ...[
            _codePanel(c),
            const SizedBox(height: 16),
            _teamPanel(c, here),
          ],
        ],
      ),
    );
  }

  Widget _panel(AoLadoColors c, String title, List<Widget> children) =>
      Container(
        padding: const EdgeInsets.all(20),
        decoration: BoxDecoration(
          color: c.surface,
          border: Border.all(color: c.line),
          borderRadius: BorderRadius.circular(16),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(title,
                style: TextStyle(
                    color: c.ink, fontSize: 18, fontWeight: FontWeight.w600)),
            const SizedBox(height: 4),
            ...children,
          ],
        ),
      );

  Widget _codePanel(AoLadoColors c) => _panel(c, 'Receber ajuda', [
        Text('Dite o código e a senha para quem vai entrar aqui.',
            style: TextStyle(color: c.muted)),
        const SizedBox(height: 16),
        ValueListenableBuilder(
          valueListenable: widget.code,
          builder: (_, value, __) => Wrap(
            spacing: 6,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              for (final part in value.text.trim().split(RegExp(r'\s+')))
                if (part.isNotEmpty)
                  Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                    decoration: BoxDecoration(
                        color: c.hereSoft,
                        borderRadius: BorderRadius.circular(8)),
                    child: Text(part, style: _mono(c, 26)),
                  ),
              QuietButton('Copiar',
                  icon: Icons.copy_outlined,
                  onPressed: () =>
                      _copy(value.text.replaceAll(RegExp(r'\s'), ''))),
            ],
          ),
        ),
        const SizedBox(height: 12),
        ValueListenableBuilder(
          valueListenable: widget.password,
          builder: (_, value, __) => Wrap(
            spacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text('Senha', style: TextStyle(color: c.muted)),
              Text(value.text.isEmpty ? '-' : value.text, style: _mono(c, 18)),
              QuietButton('Trocar a senha',
                  icon: Icons.refresh, onPressed: widget.onNewPassword),
            ],
          ),
        ),
      ]);

  TextStyle _mono(AoLadoColors c, double size) => TextStyle(
      color: c.here,
      fontFamily: 'AtkinsonMono',
      fontSize: size,
      fontWeight: FontWeight.w600);

  Widget _teamPanel(AoLadoColors c, Here here) =>
      _panel(c, 'Colocar na equipe', [
        Text(
            here.canRegister
                ? 'A equipe entra quando precisar, sem ninguém ditar nada. No site, use Adicionar computador e digite o código aqui.'
                : 'Instale o programa neste computador para colocá-lo na equipe. Por enquanto, só no Windows.',
            style: TextStyle(color: c.muted)),
        if (here.canRegister) ...[
          const SizedBox(height: 16),
          Row(crossAxisAlignment: CrossAxisAlignment.end, children: [
            Expanded(
              child: LabeledField(
                  label: 'Código do site',
                  controller: _enrollment,
                  onSubmitted: _register),
            ),
            const SizedBox(width: 12),
            PrimaryButton(_busy ? 'Colocando…' : 'Colocar na equipe',
                busy: _busy, onPressed: _register),
          ]),
          const SizedBox(height: 8),
          Text(
              'O Windows vai pedir permissão. Depois disso, código e senha avulsos deixam de abrir este computador.',
              style: TextStyle(color: c.muted, fontSize: 13)),
        ],
      ]);
}
