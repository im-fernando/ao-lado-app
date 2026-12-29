import 'package:flutter/material.dart';

import 'client.dart';
import 'colors.dart';
import 'computers_view.dart';
import 'here_view.dart';
import 'home.dart';
import 'logo.dart';

/// Qual página está aberta. Fica fora da janela porque o RustDesk também manda abrir os ajustes.
final shellPage = ValueNotifier(ShellPage.computers);

enum ShellPage { computers, byCode, here, settings }

/// A janela principal: a barra de um lado, a página do outro.
class AoLadoShell extends StatefulWidget {
  const AoLadoShell({
    super.key,
    required this.client,
    required this.server,
    required this.onServer,
    required this.onConnect,
    required this.byCode,
    required this.code,
    required this.password,
    required this.onNewPassword,
    required this.settings,
    required this.onSite,
    this.notice,
  });
  final AoLadoClient client;
  final String server;
  final ValueChanged<String> onServer;
  final Connect onConnect;

  /// A tela do RustDesk para entrar por código.
  final Widget byCode;
  final ValueNotifier<TextEditingValue> code, password;
  final VoidCallback onNewPassword;

  /// Montada só quando se abre: ela pergunta muita coisa ao motor.
  final WidgetBuilder settings;
  final ValueChanged<String> onSite;

  /// Avisos do RustDesk: instalar, permissões do sistema.
  final Widget? notice;

  @override
  State<AoLadoShell> createState() => _AoLadoShellState();
}

class _AoLadoShellState extends State<AoLadoShell> {
  bool _settingsOpened = false;
  late String _server = widget.server;

  static const _pages = [
    (ShellPage.computers, 'Computadores', Icons.desktop_windows_outlined),
    (ShellPage.byCode, 'Entrar por código', Icons.arrow_forward),
    (ShellPage.here, 'Este computador', Icons.pin_outlined),
  ];

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
      valueListenable: shellPage, builder: (context, page, _) => _window(page));

  Widget _window(ShellPage page) {
    final c = AoLadoColors.of(context);
    if (page == ShellPage.settings) _settingsOpened = true;
    return ColoredBox(
      color: c.app,
      child: Row(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        Container(
          width: 208,
          decoration: BoxDecoration(
              color: c.surface,
              border: Border(right: BorderSide(color: c.line))),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              const Padding(
                padding: EdgeInsets.fromLTRB(20, 20, 20, 16),
                child:
                    Align(alignment: Alignment.centerLeft, child: AoLadoLogo()),
              ),
              for (final (target, label, icon) in _pages)
                NavItem(label, icon,
                    selected: page == target,
                    onTap: () => shellPage.value = target),
              Expanded(
                child: Align(
                  alignment: Alignment.bottomCenter,
                  child: SingleChildScrollView(child: widget.notice),
                ),
              ),
              if (_server.startsWith('https://'))
                NavItem('Equipe e histórico', Icons.open_in_new,
                    onTap: () => widget.onSite(_server)),
              NavItem('Ajustes', Icons.settings_outlined,
                  selected: page == ShellPage.settings,
                  onTap: () => shellPage.value = ShellPage.settings),
              const SizedBox(height: 12),
            ],
          ),
        ),
        Expanded(
          // Todas ficam vivas: a de código é quem atualiza o estado do serviço.
          child: IndexedStack(
            index: page.index,
            sizing: StackFit.expand,
            children: [
              AoLadoHome(
                client: widget.client,
                server: _server,
                onServer: (s) {
                  setState(() => _server = s);
                  widget.onServer(s);
                },
                onConnect: widget.onConnect,
              ),
              widget.byCode,
              HereView(
                client: widget.client,
                server: _server,
                code: widget.code,
                password: widget.password,
                onNewPassword: widget.onNewPassword,
              ),
              _settingsOpened
                  ? Builder(builder: widget.settings)
                  : const SizedBox(),
            ],
          ),
        ),
      ]),
    );
  }
}

class NavItem extends StatelessWidget {
  const NavItem(this.label, this.icon,
      {super.key, required this.onTap, this.selected = false});
  final String label;
  final IconData icon;
  final VoidCallback onTap;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 2),
      child: Semantics(
        button: true,
        selected: selected,
        child: Material(
          color: selected ? c.hereSoft : Colors.transparent,
          borderRadius: BorderRadius.circular(10),
          child: InkWell(
            borderRadius: BorderRadius.circular(10),
            hoverColor: c.sunken,
            onTap: onTap,
            child: Container(
              height: 40,
              padding: const EdgeInsets.symmetric(horizontal: 10),
              child: Row(children: [
                Icon(icon, size: 20, color: selected ? c.here : c.muted),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(label,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                          color: selected ? c.here : c.muted,
                          fontWeight:
                              selected ? FontWeight.w600 : FontWeight.w400)),
                ),
              ]),
            ),
          ),
        ),
      ),
    );
  }
}
