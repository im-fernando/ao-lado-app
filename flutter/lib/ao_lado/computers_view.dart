import 'dart:async';

import 'package:flutter/material.dart';

import 'client.dart';
import 'colors.dart';
import 'computer_view.dart';
import 'widgets.dart';

typedef Connect = void Function(String engineId,
    {required String name, required bool files});

String _plain(String text) {
  const from = 'áàâãäéèêëíìîïóòôõöúùûüç';
  const to = 'aaaaaeeeeiiiiooooouuuuc';
  final lower = text.toLowerCase();
  final out = StringBuffer();
  for (final ch in lower.split('')) {
    final i = from.indexOf(ch);
    out.write(i < 0 ? ch : to[i]);
  }
  return out.toString();
}

/// Por cliente, em ordem alfabética, só o que casa com a busca.
Map<String, List<Computer>> groupByCustomer(List<Computer> all, String search) {
  final wanted = _plain(search.trim());
  final found = all
      .where((c) => _plain('${c.name} ${c.customer}').contains(wanted))
      .toList()
    ..sort((a, b) => _plain('${a.customer}\u0000${a.name}')
        .compareTo(_plain('${b.customer}\u0000${b.name}')));
  final groups = <String, List<Computer>>{};
  for (final c in found) {
    groups.putIfAbsent(c.customer, () => []).add(c);
  }
  return groups;
}

class ComputersView extends StatefulWidget {
  const ComputersView(
      {super.key,
      required this.client,
      required this.onConnect,
      required this.onSignedOut});
  final AoLadoClient client;
  final Connect onConnect;
  final ValueChanged<String?> onSignedOut;

  @override
  State<ComputersView> createState() => _ComputersViewState();
}

class _ComputersViewState extends State<ComputersView> {
  final _search = TextEditingController();
  Timer? _timer;
  List<Organization> _organizations = [];
  Organization? _current;
  List<Computer>? _computers;
  String? _error;

  /// O computador que está abrindo: segundo clique não pede outra entrada.
  String? _entering;

  /// O computador aberto por dentro.
  String? _open;

  @override
  void initState() {
    super.initState();
    _load();
    _timer = Timer.periodic(const Duration(seconds: 30), (_) => _load());
  }

  @override
  void dispose() {
    _timer?.cancel();
    _search.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      if (_organizations.isEmpty) {
        final all = await widget.client.organizations();
        if (!mounted) return;
        _organizations = all;
        _current = all.isEmpty ? null : all.first;
      }
      final asked = _current;
      final list = asked == null
          ? <Computer>[]
          : await widget.client.computers(asked.id);
      // Trocou de organização enquanto esperava: esta lista é da outra.
      if (!mounted || asked != _current) return;
      setState(() {
        _computers = list;
        _error = null;
      });
    } on AoLadoError catch (e) {
      _fail(e);
    }
  }

  void _fail(AoLadoError e) {
    if (!mounted) return;
    if (e.signedOut) {
      widget.onSignedOut(e.message);
    } else {
      setState(() => _error = e.message);
    }
  }

  Future<bool> _enter(Computer computer,
      {EntryOption? option,
      String? secret,
      String? save,
      required bool files}) async {
    if (_entering != null) return false;
    setState(() {
      _entering = computer.id;
      _error = null;
    });
    try {
      final engine = await widget.client.enter(_current!.id, computer.id,
          passwordId: option?.passwordId, secret: secret, save: save);
      if (mounted) widget.onConnect(engine, name: computer.name, files: files);
      if (save != null) unawaited(_load());
      return true;
    } on AoLadoError catch (e) {
      // Com a janela da senha aberta, é ela que mostra o erro.
      if (secret != null && !e.signedOut) rethrow;
      _fail(e);
      return false;
    } finally {
      if (mounted) setState(() => _entering = null);
    }
  }

  Future<void> _typePassword(Computer computer) => showDialog(
        context: context,
        builder: (_) => PasswordDialog(
          computer: computer,
          submit: (secret, save, files) => _enter(computer,
              secret: secret, save: save ? 'PRIVATE' : null, files: files),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final computers = _computers;
    final open = computers?.where((x) => x.id == _open).firstOrNull;
    if (open != null) {
      return Padding(
        padding: const EdgeInsets.fromLTRB(24, 20, 24, 0),
        child: Column(children: [
          if (_error != null) ...[Notice(_error!), const SizedBox(height: 16)],
          Expanded(
            child: ComputerView(
              key: ValueKey(open.id),
              client: widget.client,
              organization: _current!.id,
              computer: open,
              enter: _enterButtons(open),
              onBack: () => setState(() => _open = null),
              onSignedOut: widget.onSignedOut,
            ),
          ),
        ]),
      );
    }
    final groups = groupByCustomer(computers ?? [], _search.text);
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 20, 24, 0),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(children: [
            Expanded(
              child: Text('Computadores',
                  style: TextStyle(
                      color: c.ink, fontSize: 24, fontWeight: FontWeight.w700)),
            ),
            if (_organizations.length > 1)
              DropdownButton<Organization>(
                value: _current,
                underline: const SizedBox(),
                items: [
                  for (final o in _organizations)
                    DropdownMenuItem(value: o, child: Text(o.name))
                ],
                onChanged: (o) {
                  setState(() {
                    _current = o;
                    _computers = null;
                  });
                  _load();
                },
              ),
            IconButton(
              tooltip: 'Sair da conta',
              icon: Icon(Icons.logout, color: c.muted),
              onPressed: () async {
                await widget.client.logout();
                if (mounted) widget.onSignedOut(null);
              },
            ),
          ]),
          const SizedBox(height: 12),
          LabeledField(
              label: 'Buscar',
              controller: _search,
              hint: 'Nome do computador ou do cliente',
              onChanged: (_) => setState(() {})),
          const SizedBox(height: 16),
          if (_error != null) ...[
            Notice(_error!),
            const SizedBox(height: 16),
          ],
          Expanded(
            child: computers == null
                ? Center(
                    child: _error == null
                        ? const CircularProgressIndicator()
                        : TextButton(
                            onPressed: _load,
                            child: const Text('Tentar de novo')))
                : groups.isEmpty
                    ? Text(
                        computers.isEmpty
                            ? 'Nenhum computador ainda. Quem administra a equipe adiciona pelo site.'
                            : 'Nada encontrado para “${_search.text.trim()}”.',
                        style: TextStyle(color: c.muted))
                    : ListView(children: [
                        for (final g in groups.entries) _group(c, g),
                        const SizedBox(height: 24),
                      ]),
          ),
        ],
      ),
    );
  }

  EnterButtons _enterButtons(Computer computer) => EnterButtons(
        computer: computer,
        busy: _entering == computer.id,
        onEnter: (option, files) =>
            _enter(computer, option: option, files: files),
        onType: () => _typePassword(computer),
      );

  Widget _group(AoLadoColors c, MapEntry<String, List<Computer>> group) {
    return Container(
      margin: const EdgeInsets.only(bottom: 16),
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: c.surface,
        border: Border.all(color: c.line),
        borderRadius: BorderRadius.circular(16),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            color: c.sunken,
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
            child: Text(group.key,
                style: TextStyle(color: c.ink, fontWeight: FontWeight.w600)),
          ),
          for (final (i, computer) in group.value.indexed) ...[
            if (i > 0) Divider(height: 1, thickness: 1, color: c.line),
            ComputerRow(
              computer: computer,
              enter: _enterButtons(computer),
              onOpen: () => setState(() {
                _open = computer.id;
                _error = null;
              }),
            ),
          ],
        ],
      ),
    );
  }
}

class ComputerRow extends StatelessWidget {
  const ComputerRow(
      {super.key,
      required this.computer,
      required this.enter,
      required this.onOpen});
  final Computer computer;
  final Widget enter;
  final VoidCallback onOpen;

  static const _state = {
    ComputerState.available: 'Disponível',
    ComputerState.off: 'Desligado',
    ComputerState.notEnrolled: 'Falta registrar',
  };

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final options = computer.options;
    final narrow = MediaQuery.sizeOf(context).width < 480;
    final best = computer.screens.firstOrNull ?? computer.files.firstOrNull;
    final enrolled = computer.state != ComputerState.notEnrolled;
    final dot = switch (computer.state) {
      ComputerState.available => c.here,
      ComputerState.off => c.line,
      ComputerState.notEnrolled => AoLadoColors.there,
    };
    final about = Row(children: [
      Icon(Icons.desktop_windows_outlined, color: c.muted, size: 22),
      SizedBox(width: narrow ? 10 : 16),
      Expanded(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(computer.name,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                    color: c.ink, fontSize: 15, fontWeight: FontWeight.w600)),
            const SizedBox(height: 2),
            Row(children: [
              Container(
                  width: 8,
                  height: 8,
                  decoration:
                      BoxDecoration(color: dot, shape: BoxShape.circle)),
              const SizedBox(width: 6),
              Flexible(
                child: Text(
                    [
                      _state[computer.state]!,
                      if (options.isEmpty) 'pede a senha',
                      if (best != null) best.role,
                      if (computer.os != null) computer.os!,
                      if (computer.lowDisk) 'disco quase cheio',
                    ].join(' · '),
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(color: c.muted, fontSize: 13)),
              ),
            ]),
          ],
        ),
      ),
    ]);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      child: Row(children: [
        Expanded(
          child: InkWell(
            // Sem registro ainda não há o que ver por dentro.
            onTap: enrolled ? onOpen : null,
            borderRadius: BorderRadius.circular(10),
            child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
                child: about),
          ),
        ),
        const SizedBox(width: 8),
        enter,
      ]),
    );
  }
}

extension on Computer {
  List<EntryOption> _best(bool Function(EntryOption) fits) =>
      options.where(fits).toList()
        ..sort((a, b) => b.capabilities.length - a.capabilities.length);

  /// A que mais permite vem primeiro: é a que o botão usa.
  List<EntryOption> get screens => _best((o) => o.seesScreen);
  List<EntryOption> get files => _best((o) => o.movesFiles);
}

class EnterButtons extends StatelessWidget {
  const EnterButtons(
      {super.key,
      required this.computer,
      required this.busy,
      required this.onEnter,
      required this.onType});
  final Computer computer;
  final bool busy;
  final void Function(EntryOption option, bool files) onEnter;
  final VoidCallback onType;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final options = computer.options;
    final screens = computer.screens, files = computer.files;
    final ready = computer.state == ComputerState.available;
    // No celular, o atalho dos arquivos vai para o menu: o nome precisa do espaço.
    final narrow = MediaQuery.sizeOf(context).width < 480;
    final both = files.isNotEmpty && screens.isNotEmpty;
    return Row(mainAxisSize: MainAxisSize.min, children: [
      if (both && !narrow)
        IconButton(
          tooltip: 'Arquivos de ${computer.name}',
          icon: Icon(Icons.folder_outlined, color: c.ink),
          onPressed: ready && !busy ? () => onEnter(files.first, true) : null,
        ),
      PrimaryButton(
        busy
            ? 'Abrindo…'
            : options.isEmpty || screens.isNotEmpty
                ? 'Entrar'
                : 'Arquivos',
        busy: busy,
        onPressed: !ready
            ? null
            : options.isEmpty
                ? onType
                : () => screens.isEmpty
                    ? onEnter(files.first, true)
                    : onEnter(screens.first, false),
      ),
      PopupMenuButton<VoidCallback>(
        tooltip: 'Outras formas de entrar em ${computer.name}',
        enabled: ready && !busy,
        icon: Icon(Icons.more_vert, color: c.muted),
        onSelected: (run) => run(),
        itemBuilder: (_) => [
          if (both && narrow)
            PopupMenuItem(
                value: () => onEnter(files.first, true),
                child: const Text('Abrir só os arquivos')),
          for (final o in options)
            PopupMenuItem(
                value: () => onEnter(o, !o.seesScreen),
                child: Text('Entrar com “${o.name}” (${o.role})')),
          PopupMenuItem(
              value: onType, child: const Text('Digitar outra senha')),
        ],
      ),
    ]);
  }
}

class PasswordDialog extends StatefulWidget {
  const PasswordDialog(
      {super.key, required this.computer, required this.submit});
  final Computer computer;
  final Future<bool> Function(String secret, bool save, bool files) submit;

  @override
  State<PasswordDialog> createState() => _PasswordDialogState();
}

class _PasswordDialogState extends State<PasswordDialog> {
  final _secret = TextEditingController();
  bool _save = false, _files = false, _busy = false;
  String? _error;

  @override
  void dispose() {
    _secret.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_busy) return;
    if (_secret.text.trim().isEmpty) {
      setState(() => _error = 'Digite a senha do computador.');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.submit(_secret.text, _save, _files);
      if (mounted) Navigator.of(context).pop();
    } on AoLadoError catch (e) {
      if (mounted) {
        setState(() {
          _error = e.message;
          _busy = false;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    Widget check(String label, bool value, ValueChanged<bool> set) =>
        CheckboxListTile(
          value: value,
          onChanged: _busy ? null : (v) => setState(() => set(v ?? false)),
          title: Text(label, style: TextStyle(color: c.ink, fontSize: 15)),
          activeColor: c.here,
          checkColor: c.onHere,
          contentPadding: EdgeInsets.zero,
          controlAffinity: ListTileControlAffinity.leading,
        );
    return AlertDialog(
      backgroundColor: c.surface,
      title: Text('Entrar em ${widget.computer.name}',
          style: TextStyle(color: c.ink)),
      content: SizedBox(
        width: 380,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (_error != null) ...[
                Notice(_error!),
                const SizedBox(height: 12),
              ],
              LabeledField(
                  label: 'Senha deste computador',
                  controller: _secret,
                  secret: true,
                  autofocus: true,
                  onSubmitted: _submit),
              check('Guardar só para mim', _save, (v) => _save = v),
              check('Abrir só os arquivos', _files, (v) => _files = v),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
            onPressed: _busy ? null : () => Navigator.of(context).pop(),
            child: Text('Cancelar', style: TextStyle(color: c.ink))),
        PrimaryButton(_busy ? 'Abrindo…' : 'Entrar',
            busy: _busy, onPressed: _submit),
      ],
    );
  }
}
