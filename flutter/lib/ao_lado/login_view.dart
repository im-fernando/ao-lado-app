import 'package:flutter/material.dart';

import 'client.dart';
import 'colors.dart';
import 'widgets.dart';

class LoginView extends StatefulWidget {
  const LoginView(
      {super.key,
      required this.client,
      required this.onDone,
      this.server = '',
      this.onServer,
      this.notice});
  final AoLadoClient client;
  final VoidCallback onDone;

  /// O endereço usado da última vez.
  final String server;
  final ValueChanged<String>? onServer;
  final String? notice;

  @override
  State<LoginView> createState() => _LoginViewState();
}

class _LoginViewState extends State<LoginView> {
  late final _server = TextEditingController(text: widget.server);
  final _email = TextEditingController();
  final _password = TextEditingController();
  final _code = TextEditingController();

  /// A senha já foi aceita: falta o código. Mudar e-mail ou senha volta ao começo.
  bool _asksCode = false;
  late String? _error = widget.notice;
  bool _busy = false;
  late bool _showServer = widget.server.isEmpty;

  @override
  void dispose() {
    _server.dispose();
    _email.dispose();
    _password.dispose();
    _code.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_busy) return;
    if ([_server, _email, _password, if (_asksCode) _code]
        .any((f) => f.text.trim().isEmpty)) {
      setState(() => _error = 'Preencha todos os campos.');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.client.login(_server.text, _email.text, _password.text,
          code: _asksCode ? _code.text : null);
      widget.onServer?.call(_server.text.trim());
      if (mounted) widget.onDone();
    } on AoLadoError catch (e) {
      if (mounted) {
        setState(() {
          // Pedir o código não é erro.
          _error = e.codeNeeded ? null : e.message;
          if (e.codeNeeded) _asksCode = true;
          if (_asksCode) _code.clear();
          _busy = false;
        });
      }
    }
  }

  void _restart() {
    if (_asksCode) setState(() => _asksCode = false);
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(24),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 380),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Entre na sua conta',
                  style: TextStyle(
                      color: c.ink, fontSize: 24, fontWeight: FontWeight.w700)),
              const SizedBox(height: 4),
              Text('Os computadores da sua equipe aparecem aqui.',
                  style: TextStyle(color: c.muted)),
              const SizedBox(height: 24),
              if (_error != null) ...[
                Notice(_error!),
                const SizedBox(height: 16),
              ],
              if (_showServer) ...[
                LabeledField(
                    label: 'Endereço do servidor',
                    controller: _server,
                    hint: 'https://',
                    keyboard: TextInputType.url),
                const SizedBox(height: 16),
              ],
              LabeledField(
                  label: 'E-mail',
                  controller: _email,
                  autofocus: widget.server.isNotEmpty,
                  keyboard: TextInputType.emailAddress,
                  onChanged: (_) => _restart()),
              const SizedBox(height: 16),
              LabeledField(
                  label: 'Senha da conta',
                  controller: _password,
                  secret: true,
                  onChanged: (_) => _restart(),
                  onSubmitted: _submit),
              if (_asksCode) ...[
                const SizedBox(height: 16),
                LabeledField(
                    label: 'Código do aplicativo',
                    controller: _code,
                    hint: 'Seis números, ou um de reserva',
                    autofocus: true,
                    onSubmitted: _submit),
                const SizedBox(height: 6),
                Text(
                    'Abra o autenticador no seu celular. Sem o celular, use um código de reserva.',
                    style: TextStyle(color: c.muted, fontSize: 13)),
              ],
              const SizedBox(height: 24),
              PrimaryButton(_busy ? 'Entrando…' : 'Entrar',
                  busy: _busy, onPressed: _submit),
              const SizedBox(height: 8),
              if (!_showServer)
                TextButton(
                    onPressed: () => setState(() => _showServer = true),
                    child: Text('Usar outro servidor',
                        style: TextStyle(color: c.muted))),
            ],
          ),
        ),
      ),
    );
  }
}
