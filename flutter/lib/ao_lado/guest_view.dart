import 'dart:async';

import 'package:flutter/material.dart';

import 'brand.dart';
import 'colors.dart';
import 'session_panels.dart';
import 'widgets.dart';

enum GuestStage { asking, inside, gone }

enum GuestKind {
  screen('quer entrar neste computador', 'está neste computador'),
  files('quer mexer nos arquivos daqui', 'está nos arquivos daqui'),
  camera('quer ver a câmera daqui', 'está vendo a câmera daqui'),
  terminal('quer abrir o terminal daqui', 'está no terminal daqui'),
  tunnel('quer usar a rede daqui', 'está usando a rede daqui');

  const GuestKind(this.asks, this.uses);
  final String asks, uses;
}

class GuestPermission {
  const GuestPermission(this.label, this.icon,
      {this.detail, required this.value, required this.onChanged});
  final String label;
  final IconData icon;
  final String? detail;
  final bool value;
  final ValueChanged<bool>? onChanged;
}

class GuestAction {
  const GuestAction(this.label, this.icon, this.onTap, {this.badge = 0});
  final String label;
  final IconData icon;
  final VoidCallback? onTap;
  final int badge;
}

/// A janela de quem recebe: é a que o cliente vê, e quase sempre a única.
class GuestCard extends StatefulWidget {
  const GuestCard({
    super.key,
    required this.name,
    required this.code,
    required this.kind,
    required this.stage,
    required this.permissions,
    this.actions = const [],
    this.waitsPassword = false,
    this.brand,
    this.onDrag,
    this.onMinimize,
    this.onShut,
    required this.onAccept,
    required this.onRefuse,
    required this.onRemove,
    required this.onClose,
  });
  final String name, code;
  final GuestKind kind;
  final GuestStage stage;
  final List<GuestPermission> permissions;
  final List<GuestAction> actions;

  /// Este computador só deixa entrar com senha: não há o que aceitar aqui.
  final bool waitsPassword;

  /// Sem marca cadastrada, a janela é a do Ao Lado.
  final CompanyBrand? brand;

  /// Só quando a faixa da marca faz as vezes da barra de título.
  final VoidCallback? onDrag, onMinimize, onShut;
  final VoidCallback onAccept, onRefuse, onRemove, onClose;

  @override
  State<GuestCard> createState() => _GuestCardState();
}

class _GuestCardState extends State<GuestCard> {
  DateTime? _entered, _left;
  Timer? _clock;

  @override
  void initState() {
    super.initState();
    _follow();
  }

  @override
  void didUpdateWidget(GuestCard old) {
    super.didUpdateWidget(old);
    if (old.stage != widget.stage) _follow();
  }

  void _follow() {
    _clock?.cancel();
    switch (widget.stage) {
      case GuestStage.asking:
        break;
      case GuestStage.inside:
        _entered ??= DateTime.now();
        _clock =
            Timer.periodic(const Duration(seconds: 1), (_) => setState(() {}));
      case GuestStage.gone:
        _left ??= DateTime.now();
    }
  }

  @override
  void dispose() {
    _clock?.cancel();
    super.dispose();
  }

  String get _name => widget.name.trim().isEmpty ? 'Alguém' : widget.name;

  /// De onde vem quem entrou, do jeito que a pessoa de lá entende.
  String get _origin {
    // É assim que o acesso pelo site se apresenta: ali não há código de computador.
    final byBrowser = widget.code == 'navegador';
    final how = byBrowser ? 'pelo navegador' : 'código ${widget.code}';
    final company = widget.brand?.name;
    if (company != null) return 'Da $company, $how';
    return how[0].toUpperCase() + how.substring(1);
  }

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    final brand = widget.brand;
    return ColoredBox(
      color: c.surface,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (brand != null)
            BrandBand(brand,
                onDrag: widget.onDrag,
                onMinimize: widget.onMinimize,
                onClose: widget.onShut),
          Expanded(
            child: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(20, 20, 20, 12),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: switch (widget.stage) {
                  GuestStage.asking => _asking(c),
                  GuestStage.inside => _inside(c),
                  GuestStage.gone => _gone(c),
                },
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 8, 20, 20),
            child: switch (widget.stage) {
              GuestStage.asking => widget.waitsPassword
                  ? SecondaryButton('Recusar', onPressed: widget.onRefuse)
                  : _pair(
                      SecondaryButton('Recusar', onPressed: widget.onRefuse),
                      PrimaryButton('Deixar entrar',
                          onPressed: widget.onAccept)),
              GuestStage.inside => DangerButton('Tirar daqui',
                  icon: Icons.close, onPressed: widget.onRemove),
              GuestStage.gone =>
                PrimaryButton('Fechar', onPressed: widget.onClose),
            },
          ),
        ],
      ),
    );
  }

  Widget _pair(Widget a, Widget b) => Row(children: [
        Expanded(child: a),
        const SizedBox(width: 10),
        Expanded(child: b),
      ]);

  Widget _title(AoLadoColors c, String text) => Text(text,
      style: TextStyle(
          color: c.ink,
          fontSize: 20,
          height: 1.25,
          fontWeight: FontWeight.w700));

  Widget _sub(AoLadoColors c, String text) => Padding(
      padding: const EdgeInsets.only(top: 4),
      child: Text(text, style: TextStyle(color: c.muted)));

  Widget _heading(AoLadoColors c, String text) => Padding(
      padding: const EdgeInsets.only(top: 18, bottom: 4),
      child: Text(text,
          style: TextStyle(
              color: c.ink, fontSize: 14, fontWeight: FontWeight.w600)));

  List<Widget> _asking(AoLadoColors c) => [
        _title(c, '$_name ${widget.kind.asks}'),
        _sub(c, _origin),
        const SizedBox(height: 16),
        Container(
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
              color: c.dangerSoft, borderRadius: BorderRadius.circular(10)),
          child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
            Icon(Icons.gpp_maybe_outlined, size: 20, color: c.danger),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('Foi você que pediu essa ajuda?',
                      style: TextStyle(
                          color: c.danger, fontWeight: FontWeight.w700)),
                  const SizedBox(height: 2),
                  Text(
                      'Se a pessoa ligou para você, ou falou em banco, prêmio ou estorno, recuse.',
                      style: TextStyle(color: c.ink, fontSize: 13)),
                ],
              ),
            ),
          ]),
        ),
        if (widget.waitsPassword)
          _sub(c,
              'A pessoa ainda precisa digitar a senha deste computador. Se ela não souber, não entra.'),
        if (widget.permissions.isNotEmpty) ...[
          _heading(c, 'O que essa pessoa vai poder fazer'),
          ..._permissions(),
        ],
      ];

  List<Widget> _inside(AoLadoColors c) {
    final time = DateTime.now().difference(_entered ?? DateTime.now());
    return [
      Align(
        alignment: Alignment.centerLeft,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
          decoration: BoxDecoration(
              color: AoLadoColors.there,
              borderRadius: BorderRadius.circular(6)),
          child: Text('Aqui há ${spoken(time)}',
              style: const TextStyle(
                  color: AoLadoColors.onThere,
                  fontSize: 13,
                  fontWeight: FontWeight.w600)),
        ),
      ),
      const SizedBox(height: 10),
      _title(c, '$_name ${widget.kind.uses}'),
      _sub(c, _origin),
      if (widget.actions.isNotEmpty) ...[
        const SizedBox(height: 12),
        Wrap(spacing: 8, runSpacing: 8, children: [
          for (final a in widget.actions)
            Badge(
              isLabelVisible: a.badge > 0,
              label: Text('${a.badge}'),
              child: SecondaryButton(a.label, icon: a.icon, onPressed: a.onTap),
            ),
        ]),
      ],
      if (widget.permissions.isNotEmpty) ...[
        _heading(c, 'O que essa pessoa pode fazer'),
        ..._permissions(),
      ],
    ];
  }

  List<Widget> _gone(AoLadoColors c) {
    final entered = _entered, left = _left;
    final hour = left == null
        ? ''
        : ' às ${left.hour.toString().padLeft(2, '0')}:${left.minute.toString().padLeft(2, '0')}';
    return [
      Align(
        alignment: Alignment.centerLeft,
        child: widget.brand != null
            ? CompanyLogo(widget.brand!, size: 64)
            : Container(
                width: 48,
                height: 48,
                decoration:
                    BoxDecoration(color: c.hereSoft, shape: BoxShape.circle),
                child: Icon(Icons.verified_user_outlined, color: c.here),
              ),
      ),
      const SizedBox(height: 14),
      _title(c, '$_name saiu'),
      _sub(
          c,
          entered == null || left == null
              ? 'Não chegou a entrar.'
              : 'Saiu$hour, depois de ${spoken(left.difference(entered))}. Não está mais vendo nem mexendo em nada aqui.'),
    ];
  }

  List<Widget> _permissions() => [
        for (final p in widget.permissions)
          SwitchRow(p.label,
              icon: p.icon,
              detail: p.detail,
              value: p.value,
              onChanged: p.onChanged),
      ];
}

/// Tempo como se fala.
String spoken(Duration d) {
  if (d.inMinutes < 1) return 'menos de 1 minuto';
  if (d.inHours < 1) return '${d.inMinutes} min';
  final minutes = d.inMinutes % 60;
  return minutes == 0 ? '${d.inHours} h' : '${d.inHours} h $minutes min';
}
