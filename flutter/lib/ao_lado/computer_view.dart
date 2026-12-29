// Um computador por dentro, sem abrir a tela dele: o que ele tem e o que está pesando agora.

import 'dart:async';

import 'package:flutter/material.dart';

import 'client.dart';
import 'colors.dart';
import 'sizes.dart';
import 'widgets.dart';

class ComputerView extends StatefulWidget {
  const ComputerView(
      {super.key,
      required this.client,
      required this.organization,
      required this.computer,
      required this.enter,
      required this.onBack,
      required this.onSignedOut});
  final AoLadoClient client;
  final String organization;
  final Computer computer;

  /// Os botões de entrar, os mesmos da lista.
  final Widget enter;
  final VoidCallback onBack;
  final ValueChanged<String?> onSignedOut;

  @override
  State<ComputerView> createState() => _ComputerViewState();
}

class _ComputerViewState extends State<ComputerView> {
  bool _usage = false;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final computer = widget.computer;
    Widget tab(String label, bool usage) => Semantics(
          selected: _usage == usage,
          button: true,
          child: InkWell(
            onTap: () => setState(() => _usage = usage),
            child: Container(
              height: 44,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              alignment: Alignment.center,
              decoration: BoxDecoration(
                border: Border(
                    bottom: BorderSide(
                        width: 3,
                        color: _usage == usage ? c.here : Colors.transparent)),
              ),
              child: Text(label,
                  style: TextStyle(
                      color: _usage == usage ? c.here : c.muted,
                      fontWeight:
                          _usage == usage ? FontWeight.w600 : FontWeight.w400)),
            ),
          ),
        );
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      Row(children: [
        IconButton(
            tooltip: 'Voltar aos computadores',
            icon: Icon(Icons.arrow_back, color: c.ink),
            onPressed: widget.onBack),
        const SizedBox(width: 8),
        Expanded(
          child:
              Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            Text(computer.name,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                    color: c.ink, fontSize: 24, fontWeight: FontWeight.w700)),
            Text(computer.customer,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(color: c.muted)),
          ]),
        ),
        widget.enter,
      ]),
      const SizedBox(height: 8),
      Container(
        decoration:
            BoxDecoration(border: Border(bottom: BorderSide(color: c.line))),
        child: Row(children: [tab('Resumo', false), tab('Uso agora', true)]),
      ),
      Expanded(
        child: _usage
            ? UsageTab(
                client: widget.client,
                organization: widget.organization,
                computer: computer,
                onSignedOut: widget.onSignedOut)
            : SummaryTab(
                client: widget.client,
                organization: widget.organization,
                computer: computer,
                onSignedOut: widget.onSignedOut),
      ),
    ]);
  }
}

class SummaryTab extends StatefulWidget {
  const SummaryTab(
      {super.key,
      required this.client,
      required this.organization,
      required this.computer,
      required this.onSignedOut});
  final AoLadoClient client;
  final String organization;
  final Computer computer;
  final ValueChanged<String?> onSignedOut;

  @override
  State<SummaryTab> createState() => _SummaryTabState();
}

class _SummaryTabState extends State<SummaryTab> {
  Details? _details;
  bool _loaded = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() => _error = null);
    try {
      final details =
          await widget.client.details(widget.organization, widget.computer.id);
      if (!mounted) return;
      setState(() {
        _details = details;
        _loaded = true;
      });
    } on AoLadoError catch (e) {
      if (!mounted) return;
      e.signedOut
          ? widget.onSignedOut(e.message)
          : setState(() => _error = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final d = _details;
    if (_error != null) return _Retry(_error!, _load);
    if (!_loaded) return const Center(child: CircularProgressIndicator());
    if (d == null) {
      return const _Message('Este computador ainda não contou nada de si',
          'Aparece sozinho em alguns segundos quando ele está ligado com a versão nova do app. Se não aparecer, atualize o Ao Lado nele.');
    }
    final booted = d.bootedAt;
    final machine = _Facts('Computador', [
      ('Sistema', d.system),
      (
        'Processador',
        d.cores > 0 ? '${d.processor}, ${d.cores} núcleos' : d.processor
      ),
      ('Memória', formatSize(d.memoryBytes)),
      ('Placa de vídeo', d.graphics),
      ('Modelo', d.model),
      ('Ligado há', booted == null ? null : uptime(booted, DateTime.now())),
    ]);
    final network = _Facts('Rede e uso', [
      ('Nome na rede', d.hostname),
      ('Endereço', d.addresses.join(', ')),
      ('Quem está usando', d.user),
      ('Ao Lado', d.appVersion.isEmpty ? null : 'Versão ${d.appVersion}'),
    ]);
    return ListView(
        padding: const EdgeInsets.symmetric(vertical: 16),
        children: [
          for (final disk in d.disks.where((x) => x.almostFull))
            Container(
              margin: const EdgeInsets.only(bottom: 16),
              padding: const EdgeInsets.all(14),
              decoration: BoxDecoration(
                  color: c.thereSoft, borderRadius: BorderRadius.circular(10)),
              child: Text(
                  'O disco ${disk.name} está quase cheio: sobram ${formatSize(disk.free)} de ${formatSize(disk.total)}.${disk.system ? ' É onde está o sistema, e costuma deixar tudo lento.' : ''}',
                  style: TextStyle(color: c.thereInk)),
            ),
          LayoutBuilder(
            builder: (_, box) => box.maxWidth < 760
                ? Column(
                    children: [machine, const SizedBox(height: 16), network])
                : Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
                    Expanded(child: machine),
                    const SizedBox(width: 16),
                    Expanded(child: network),
                  ]),
          ),
          const SizedBox(height: 16),
          _Tiles([
            for (final disk in d.disks)
              Meter(
                  icon: Icons.storage_outlined,
                  name: disk.system
                      ? '${disk.name} (sistema)'
                      : 'Disco ${disk.name}',
                  value: '${formatPercent((disk.used * 100).round())} usado',
                  detail:
                      'Sobram ${formatSize(disk.free)} de ${formatSize(disk.total)}',
                  fill: disk.used,
                  high: disk.almostFull),
          ]),
        ]);
  }
}

class UsageTab extends StatefulWidget {
  const UsageTab(
      {super.key,
      required this.client,
      required this.organization,
      required this.computer,
      required this.onSignedOut});
  final AoLadoClient client;
  final String organization;
  final Computer computer;
  final ValueChanged<String?> onSignedOut;

  @override
  State<UsageTab> createState() => _UsageTabState();
}

/// Perguntar é o que faz o computador de lá medir: janela escondida, para de perguntar.
class _UsageTabState extends State<UsageTab> with WidgetsBindingObserver {
  Timer? _timer;
  Usage? _usage;
  bool _canEnd = false, _byMemory = false, _asking = false;

  /// A janela à vista, e esta página dentro dela: as outras páginas do app ficam por cima.
  bool _window = true, _page = true;
  bool get _visible => _window && _page;
  String? _error;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _load();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _timer?.cancel();
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // Sem foco ainda se vê; minimizada ou escondida, não.
    final visible = state == AppLifecycleState.resumed ||
        state == AppLifecycleState.inactive;
    if (visible == _window) return;
    _window = visible;
    _load();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final visible = Visibility.of(context);
    if (visible == _page) return;
    _page = visible;
    _load();
  }

  Future<void> _load() async {
    _timer?.cancel();
    if (_asking ||
        !_visible ||
        widget.computer.state != ComputerState.available) {
      return;
    }
    _asking = true;
    try {
      final (usage, canEnd) =
          await widget.client.usage(widget.organization, widget.computer.id);
      if (!mounted) return;
      setState(() {
        _usage = usage;
        _canEnd = canEnd;
        _error = null;
      });
    } on AoLadoError catch (e) {
      if (!mounted) return;
      if (e.signedOut) return widget.onSignedOut(e.message);
      setState(() => _error = e.message);
    } finally {
      _asking = false;
    }
    if (mounted && _visible) {
      _timer = Timer(const Duration(seconds: 2), _load);
    }
  }

  Future<void> _end(Program program) async {
    await showDialog(
      context: context,
      builder: (_) => EndProgramDialog(
        computer: widget.computer.name,
        program: program.name,
        submit: () => widget.client
            .endProgram(widget.organization, widget.computer.id, program),
      ),
    );
    if (mounted) unawaited(_load());
  }

  @override
  void didUpdateWidget(UsageTab old) {
    super.didUpdateWidget(old);
    if (old.computer.state != widget.computer.state) _load();
  }

  @override
  Widget build(BuildContext context) {
    final u = _usage;
    if (widget.computer.state != ComputerState.available) {
      return const _Message('O computador está desligado',
          'O uso aparece aqui assim que ele voltar.');
    }
    if (_error != null) return _Retry(_error!, _load);
    if (u == null) {
      return const _Message('Perguntando ao computador…',
          'Costuma levar até 10 segundos. Se não aparecer, atualize o Ao Lado nele.');
    }
    final memory = u.memoryTotal > 0 ? u.memoryUsed / u.memoryTotal : 0.0;
    final programs = [...u.programs]..sort((a, b) => _byMemory
        ? b.memory.compareTo(a.memory)
        : b.processor.compareTo(a.processor));
    return ListView(
        padding: const EdgeInsets.symmetric(vertical: 16),
        children: [
          _Tiles([
            Meter(
                icon: Icons.memory,
                name: 'Processador',
                value: formatPercent(u.processor),
                detail: u.processor > 85 ? 'Quase no limite' : 'Tranquilo',
                fill: u.processor / 100,
                high: u.processor > 85),
            Meter(
                icon: Icons.sd_card_outlined,
                name: 'Memória',
                value: formatPercent((memory * 100).round()),
                detail:
                    '${formatSize(u.memoryUsed)} de ${formatSize(u.memoryTotal)}',
                fill: memory,
                high: memory > .85),
            Meter(
                icon: Icons.storage_outlined,
                name: 'Disco',
                value: formatRate(u.disk),
                detail: 'Lendo e gravando'),
            Meter(
                icon: Icons.lan_outlined,
                name: 'Rede',
                value: formatRate(u.received),
                detail: 'Recebendo. Mandando ${formatRate(u.sent)}'),
          ]),
          const SizedBox(height: 16),
          _programs(programs),
        ]);
  }

  Widget _programs(List<Program> programs) {
    final c = AoLadoColors.of(context);
    // Sem espaço para colunas, os números vão embaixo do nome.
    final narrow = MediaQuery.sizeOf(context).width < 640;
    Widget column(String label, bool memory) => SizedBox(
          width: 128,
          child: TextButton(
            onPressed: () => setState(() => _byMemory = memory),
            child: Text(_byMemory == memory ? '$label ↓' : label,
                maxLines: 1,
                style: TextStyle(
                    color: _byMemory == memory ? c.here : c.muted,
                    fontSize: 13,
                    fontWeight: FontWeight.w600)),
          ),
        );
    Widget number(String text) => SizedBox(
        width: 128,
        child: Text(text,
            textAlign: TextAlign.center,
            style: TextStyle(
                color: c.ink,
                fontFeatures: const [FontFeature.tabularFigures()])));
    return Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
          color: c.surface,
          border: Border.all(color: c.line),
          borderRadius: BorderRadius.circular(16)),
      child: Column(children: [
        Container(
          color: c.sunken,
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          child: Row(children: [
            Expanded(
                child: Text('O que está rodando',
                    style: TextStyle(
                        color: c.muted,
                        fontSize: 13,
                        fontWeight: FontWeight.w600))),
            if (!narrow) column('Processador', false),
            if (!narrow) column('Memória', true),
            if (_canEnd && !narrow) const SizedBox(width: 112),
          ]),
        ),
        for (final (i, p) in programs.indexed) ...[
          if (i > 0) Divider(height: 1, thickness: 1, color: c.line),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
            child: Row(children: [
              Expanded(
                child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(p.name,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                              color: c.ink, fontWeight: FontWeight.w600)),
                      Text(
                          narrow
                              ? '${formatPercent(p.processor)} · ${formatSize(p.memory)}'
                              : p.count > 1
                                  ? '${p.file}, ${p.count} processos'
                                  : p.file,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(color: c.muted, fontSize: 13)),
                    ]),
              ),
              if (!narrow) number(formatPercent(p.processor)),
              if (!narrow) number(formatSize(p.memory)),
              if (_canEnd)
                SizedBox(
                  width: 112,
                  child: Align(
                    alignment: Alignment.centerRight,
                    child: p.isProtected
                        ? Text('Do sistema',
                            style: TextStyle(color: c.muted, fontSize: 13))
                        : Semantics(
                            label: 'Encerrar ${p.name}',
                            child: SecondaryButton('Encerrar',
                                onPressed: () => _end(p))),
                  ),
                ),
            ]),
          ),
        ],
      ]),
    );
  }
}

class EndProgramDialog extends StatefulWidget {
  const EndProgramDialog(
      {super.key,
      required this.computer,
      required this.program,
      required this.submit});
  final String computer, program;
  final Future<void> Function() submit;

  @override
  State<EndProgramDialog> createState() => _EndProgramDialogState();
}

class _EndProgramDialogState extends State<EndProgramDialog> {
  bool _busy = false;
  String? _error;

  Future<void> _submit() async {
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.submit();
      if (mounted) Navigator.of(context).pop();
    } on AoLadoError catch (e) {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = e.message;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return AlertDialog(
      backgroundColor: c.surface,
      title:
          Text('Encerrar ${widget.program}?', style: TextStyle(color: c.ink)),
      content: SizedBox(
        width: 380,
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          if (_error != null) ...[Notice(_error!), const SizedBox(height: 12)],
          Text(
              'Fecha em ${widget.computer}, na frente de quem está usando. O que não foi salvo nele se perde.',
              style: TextStyle(color: c.ink)),
        ]),
      ),
      actions: [
        TextButton(
            onPressed: _busy ? null : () => Navigator.of(context).pop(),
            child: Text('Cancelar', style: TextStyle(color: c.ink))),
        DangerButton(_busy ? 'Encerrando…' : 'Encerrar',
            onPressed: _busy ? null : _submit),
      ],
    );
  }
}

class Meter extends StatelessWidget {
  const Meter(
      {super.key,
      required this.icon,
      required this.name,
      required this.value,
      required this.detail,
      this.fill,
      this.high = false});
  final IconData icon;
  final String name, value, detail;

  /// De 0 a 1. Sem ele não há barra: rede não tem um "cheio" que se conheça.
  final double? fill;
  final bool high;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
          color: c.surface,
          border: Border.all(color: c.line),
          borderRadius: BorderRadius.circular(16)),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Row(children: [
          Icon(icon, size: 18, color: c.muted),
          const SizedBox(width: 8),
          Expanded(
              child: Text(name,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                      color: c.muted,
                      fontSize: 13,
                      fontWeight: FontWeight.w600))),
        ]),
        const SizedBox(height: 8),
        Text(value,
            maxLines: 1,
            style: TextStyle(
                color: high ? c.danger : c.ink,
                fontSize: 24,
                fontWeight: FontWeight.w700)),
        if (fill != null) ...[
          const SizedBox(height: 8),
          ExcludeSemantics(
            child: LinearProgressIndicator(
                value: fill!.clamp(0.0, 1.0),
                minHeight: 6,
                borderRadius: BorderRadius.circular(3),
                color: high ? c.danger : c.here,
                backgroundColor: c.sunken),
          ),
        ],
        // O mesmo tamanho dos que têm barra.
        SizedBox(height: fill == null ? 22 : 8),
        Text(detail, style: TextStyle(color: c.muted, fontSize: 13)),
      ]),
    );
  }
}

/// Quantos couberem por linha, todos da mesma largura.
class _Tiles extends StatelessWidget {
  const _Tiles(this.children);
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => LayoutBuilder(builder: (_, box) {
        final columns = box.maxWidth >= 860
            ? 4
            : box.maxWidth >= 440
                ? 2
                : 1;
        final width = (box.maxWidth - 16 * (columns - 1)) / columns;
        return Wrap(spacing: 16, runSpacing: 16, children: [
          for (final child in children) SizedBox(width: width, child: child)
        ]);
      });
}

class _Facts extends StatelessWidget {
  const _Facts(this.title, this.facts);
  final String title;
  final List<(String, String?)> facts;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(20),
      decoration: BoxDecoration(
          color: c.surface,
          border: Border.all(color: c.line),
          borderRadius: BorderRadius.circular(16)),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Text(title,
            style: TextStyle(
                color: c.ink, fontSize: 17, fontWeight: FontWeight.w600)),
        for (final (label, value) in facts)
          if (value != null && value.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 12),
              child:
                  Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
                SizedBox(
                    width: 160,
                    child: Text(label, style: TextStyle(color: c.muted))),
                Expanded(
                    child:
                        SelectableText(value, style: TextStyle(color: c.ink))),
              ]),
            ),
      ]),
    );
  }
}

class _Message extends StatelessWidget {
  const _Message(this.title, this.text);
  final String title, text;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 420),
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          Text(title,
              textAlign: TextAlign.center,
              style: TextStyle(
                  color: c.ink, fontSize: 17, fontWeight: FontWeight.w600)),
          const SizedBox(height: 8),
          Text(text,
              textAlign: TextAlign.center, style: TextStyle(color: c.muted)),
        ]),
      ),
    );
  }
}

class _Retry extends StatelessWidget {
  const _Retry(this.error, this.onRetry);
  final String error;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => Padding(
        padding: const EdgeInsets.symmetric(vertical: 16),
        child: Column(children: [
          Notice(error),
          const SizedBox(height: 12),
          SecondaryButton('Tentar de novo', onPressed: onRetry),
        ]),
      );
}
