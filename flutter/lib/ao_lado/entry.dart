// O encaixe no RustDesk: a tela do Ao Lado e a de sempre, por ID, lado a lado em abas.

import 'package:flutter/material.dart';

import '../common.dart';
import '../models/platform_model.dart';
import 'client.dart';
import 'home.dart';

const _serverOption = 'ao-lado-server';

class AoLadoTabs extends StatefulWidget {
  const AoLadoTabs({super.key, required this.byId});
  final Widget byId;

  @override
  State<AoLadoTabs> createState() => _AoLadoTabsState();
}

class _AoLadoTabsState extends State<AoLadoTabs>
    with SingleTickerProviderStateMixin {
  late final _tabs = TabController(length: 2, vsync: this)
    ..addListener(() => setState(() {}));

  @override
  void dispose() {
    _tabs.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Column(children: [
      TabBar(
          controller: _tabs,
          tabs: const [Tab(text: 'Computadores'), Tab(text: 'Por ID')]),
      Expanded(
        // As duas ficam vivas: a de ID é quem atualiza o estado do serviço.
        child: IndexedStack(
          index: _tabs.index,
          sizing: StackFit.expand,
          children: [
            AoLadoHome(
              client: AoLadoClient((r) => bind.aoLadoAsk(request: r)),
              server: bind.mainGetLocalOption(key: _serverOption),
              onServer: (s) =>
                  bind.mainSetLocalOption(key: _serverOption, value: s),
              onConnect: (engineId, {required files}) =>
                  connect(context, engineId, isFileTransfer: files),
            ),
            widget.byId,
          ],
        ),
      ),
    ]);
  }
}
