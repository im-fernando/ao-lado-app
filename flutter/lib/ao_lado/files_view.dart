import 'package:flutter/material.dart';

import 'colors.dart';
import 'widgets.dart';

/// A janela de arquivos: verde é este computador, amarelo é o outro. As listas vêm de fora.
class FilesFrame extends StatelessWidget {
  const FilesFrame({
    super.key,
    required this.there,
    required this.localList,
    required this.remoteList,
    required this.sendCount,
    required this.bringCount,
    required this.onSend,
    required this.onBring,
    required this.transfers,
  });

  /// O nome do outro computador.
  final String there;
  final Widget localList, remoteList, transfers;
  final int sendCount, bringCount;
  final VoidCallback? onSend, onBring;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return ColoredBox(
      color: c.app,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 16, 20, 16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text('Arquivos',
                style: TextStyle(
                    color: c.ink, fontSize: 22, fontWeight: FontWeight.w700)),
            Text(
                'Escolha e use os botões do meio. Dá para arrastar da sua área de trabalho para o lado de lá.',
                style: TextStyle(color: c.muted)),
            const SizedBox(height: 14),
            Expanded(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(
                      child: _side(c, 'Este computador', localList,
                          color: const Color(0xFF0F5B4C), ink: Colors.white)),
                  SizedBox(
                    width: 152,
                    child: Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 8),
                      child: Column(
                        mainAxisAlignment: MainAxisAlignment.center,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          ThereButton(_label('Mandar', sendCount),
                              icon: Icons.arrow_forward, onPressed: onSend),
                          const SizedBox(height: 10),
                          SecondaryButton(_label('Trazer', bringCount),
                              icon: Icons.arrow_back, onPressed: onBring),
                        ],
                      ),
                    ),
                  ),
                  Expanded(
                      child: _side(c, there, remoteList,
                          color: AoLadoColors.there,
                          ink: AoLadoColors.onThere)),
                ],
              ),
            ),
            const SizedBox(height: 14),
            transfers,
          ],
        ),
      ),
    );
  }

  static String _label(String verb, int count) =>
      count == 0 ? verb : '$verb $count';

  Widget _side(AoLadoColors c, String title, Widget list,
          {required Color color, required Color ink}) =>
      Container(
        clipBehavior: Clip.antiAlias,
        decoration: BoxDecoration(
          color: c.surface,
          border: Border.all(color: c.line),
          borderRadius: BorderRadius.circular(14),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Container(
              color: color,
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
              child: Row(children: [
                Icon(Icons.desktop_windows_outlined, size: 18, color: ink),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(title,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                          color: ink,
                          fontSize: 15,
                          fontWeight: FontWeight.w600)),
                ),
              ]),
            ),
            Expanded(child: list),
          ],
        ),
      );
}

/// Um botão só de ícone, com nome para quem passa o mouse e para o leitor de tela.
class FileTool extends StatelessWidget {
  const FileTool(this.label, this.icon, {super.key, this.onPressed});
  final String label;
  final IconData icon;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return IconButton(
      tooltip: label,
      onPressed: onPressed,
      icon: Icon(icon, size: 19),
      color: c.muted,
      disabledColor: c.line,
      hoverColor: c.sunken,
      padding: EdgeInsets.zero,
      constraints: const BoxConstraints(minWidth: 34, minHeight: 34),
      splashRadius: 18,
    );
  }
}

enum TransferStage { waiting, going, paused, failed, done }

class Transfer {
  const Transfer({
    required this.name,
    required this.bringing,
    required this.stage,
    required this.detail,
    this.progress,
    this.onResume,
    this.onRemove,
    this.deleting = false,
    this.title,
  });
  final String name, detail;

  /// Quando a frase de quem entra não serve, como na janela de quem recebe.
  final String? title;

  /// De lá para cá.
  final bool bringing, deleting;
  final TransferStage stage;
  final double? progress;
  final VoidCallback? onResume;
  final VoidCallback? onRemove;
}

/// O que está indo e vindo, embaixo das listas.
class TransferList extends StatelessWidget {
  const TransferList(this.transfers,
      {super.key, required this.there, this.maxHeight = 190});
  final double maxHeight;
  final List<Transfer> transfers;
  final String there;

  @override
  Widget build(BuildContext context) {
    final c = AoLadoColors.of(context);
    return Container(
      constraints: BoxConstraints(maxHeight: maxHeight),
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: c.surface,
        border: Border.all(color: c.line),
        borderRadius: BorderRadius.circular(14),
      ),
      child: transfers.isEmpty
          ? Padding(
              padding: const EdgeInsets.all(14),
              child: Row(children: [
                Icon(Icons.swap_horiz, size: 20, color: c.muted),
                const SizedBox(width: 10),
                Text('Nada indo nem vindo agora.',
                    style: TextStyle(color: c.muted)),
              ]),
            )
          : ListView.separated(
              shrinkWrap: true,
              itemCount: transfers.length,
              separatorBuilder: (_, __) => Divider(height: 1, color: c.line),
              itemBuilder: (_, i) => _row(c, transfers[i]),
            ),
    );
  }

  Widget _row(AoLadoColors c, Transfer t) {
    final failed = t.stage == TransferStage.failed;
    final done = t.stage == TransferStage.done;
    final title = t.title ??
        (t.deleting
            ? '${done ? 'Apagado' : 'Apagando'}: ${t.name}'
            : t.bringing
                ? '${done ? 'Trazido' : 'Trazendo'} de $there: ${t.name}'
                : '${done ? 'Mandado' : 'Mandando'} para $there: ${t.name}');
    return Padding(
      padding: const EdgeInsets.fromLTRB(14, 8, 8, 8),
      child: Row(children: [
        Icon(
            t.deleting
                ? Icons.delete_outline
                : t.bringing
                    ? Icons.arrow_back
                    : Icons.arrow_forward,
            size: 20,
            color: failed
                ? c.danger
                : done
                    ? c.here
                    : c.thereInk),
        const SizedBox(width: 12),
        Expanded(
          flex: 3,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(title,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: c.ink, fontWeight: FontWeight.w600)),
              Text(t.detail,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                      color: failed ? c.danger : c.muted, fontSize: 13)),
            ],
          ),
        ),
        if (t.progress != null) ...[
          const SizedBox(width: 12),
          Expanded(
            flex: 2,
            child: ClipRRect(
              borderRadius: BorderRadius.circular(3),
              child: LinearProgressIndicator(
                  value: t.progress!.clamp(0.0, 1.0),
                  minHeight: 6,
                  color: done ? c.here : AoLadoColors.there,
                  backgroundColor: c.sunken),
            ),
          ),
        ],
        if (t.stage == TransferStage.paused && t.onResume != null) ...[
          const SizedBox(width: 12),
          SecondaryButton('Continuar', onPressed: t.onResume),
        ],
        if (t.onRemove != null)
          FileTool(done || failed ? 'Tirar da lista' : 'Cancelar', Icons.close,
              onPressed: t.onRemove),
      ]),
    );
  }
}

/// Só o nome: a pasta já está à vista, e o caminho inteiro empurra o nome para fora.
String fileName(String path) {
  final parts = path.split(RegExp(r'[/\\]')).where((p) => p.isNotEmpty);
  return parts.isEmpty ? path : parts.last;
}

String fileDate(DateTime d) {
  String two(int n) => n.toString().padLeft(2, '0');
  return '${two(d.day)}/${two(d.month)}/${d.year} ${two(d.hour)}:${two(d.minute)}';
}
