/// Número com vírgula. Grande sai sem casa decimal: ninguém decide nada por 0,4 GB em 238.
String _number(double value, {required bool decimal}) {
  final text = value.toStringAsFixed(decimal ? 1 : 0);
  return (text.endsWith('.0') ? text.substring(0, text.length - 2) : text)
      .replaceAll('.', ',');
}

String formatSize(num bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var value = bytes.toDouble();
  var unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return '${_number(value, decimal: unit > 0 && value < 100)} ${units[unit]}';
}

String formatRate(num bytesPerSecond) =>
    bytesPerSecond < 1024 ? '0' : '${formatSize(bytesPerSecond)}/s';

String formatPercent(num value) =>
    '${_number(value.toDouble(), decimal: value < 10)}%';

/// Há quanto tempo está ligado. Passou de uma semana, reiniciar costuma ajudar.
String uptime(DateTime bootedAt, DateTime now) {
  final hours = now.difference(bootedAt).inHours;
  if (hours < 1) return 'menos de 1 hora';
  if (hours < 48) return hours == 1 ? '1 hora' : '$hours horas';
  final days = hours ~/ 24;
  return days >= 7 ? '$days dias. Vale reiniciar' : '$days dias';
}
