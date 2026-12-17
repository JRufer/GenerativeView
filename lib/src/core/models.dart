import 'dart:io';
import 'dart:convert';
import 'dart:typed_data';

/// Join a folder path [dir] and file [name] using normalized forward slashes
/// so Windows paths (`C:\Pictures` or `C:/Pictures/`) never produce mixed
/// separators (`C:\Pictures/img.png`).
String joinMediaPath(String dir, String name) {
  final normalizedDir = dir.replaceAll('\\', '/');
  if (normalizedDir.isEmpty) return name;
  return normalizedDir.endsWith('/')
      ? '$normalizedDir$name'
      : '$normalizedDir/$name';
}

/// One image or video in the current view.
class MediaItem {
  const MediaItem({
    required this.id,
    required this.dir,
    required this.name,
    required this.isVideo,
    required this.width,
    required this.height,
    required this.mtime,
    required this.size,
    required this.durationMs,
    this.rating = 0,
    this.flag = Flag.none,
    this.audience = 0,
    this.generated = true,
  });

  final int id;
  final String dir;
  final String name;
  final bool isVideo;
  final int width;
  final int height;

  /// Modification time, milliseconds since the epoch.
  final int mtime;
  final int size;
  final int durationMs;

  /// What the user said about it, as of the query (see [Note]).
  final int rating;
  final Flag flag;

  /// Who it suits on the film-rating scale, as the user has chosen to
  /// judge it: 0 not rated yet, then 1 G to 5 NC-17 (see `audience.dart`).
  final int audience;

  /// Whether the file carries generation data (a prompt or workflow) to
  /// remake it from, as the index found it.
  final bool generated;

  String get path => joinMediaPath(dir, name);

  /// Changes whenever the file's contents may have.
  String get version => '$id/$mtime/$size';

  double get aspect => (width > 0 && height > 0) ? width / height : 1.0;
}

/// The result of a folder query. Wraps the core's packed buffer and decodes
/// rows on demand, so receiving ten thousand items costs nothing up front.
class ItemList {
  ItemList._(this._data, this.length, this._dirs, this._strings)
    : _cache = List<MediaItem?>.filled(length, null);

  static const int _header = 16;
  static const int _row = 48;

  final ByteData _data;
  final int length;
  final List<String> _dirs;
  final int _strings;
  final List<MediaItem?> _cache;

  static final ItemList empty = ItemList.parse(
    Uint8List.fromList(const [
      0x47,
      0x56,
      0x51,
      0x31,
      0,
      0,
      0,
      0,
      0,
      0,
      0,
      0,
      0,
      0,
      0,
      0,
    ]),
  );

  factory ItemList.parse(Uint8List bytes) {
    final d = ByteData.sublistView(bytes);
    if (bytes.length < _header || d.getUint32(0, Endian.little) != 0x31515647) {
      throw const FormatException('not a packed query result');
    }
    final rows = d.getUint32(4, Endian.little);
    final dirCount = d.getUint32(8, Endian.little);
    final dirTable = _header + rows * _row;
    final strings = dirTable + dirCount * 8;
    final dirs = List<String>.generate(dirCount, (i) {
      final off = d.getUint32(dirTable + i * 8, Endian.little);
      final len = d.getUint32(dirTable + i * 8 + 4, Endian.little);
      return utf8.decode(
        Uint8List.sublistView(bytes, strings + off, strings + off + len),
      );
    }, growable: false);
    return ItemList._(d, rows, dirs, strings);
  }

  bool get isEmpty => length == 0;
  bool get isNotEmpty => length != 0;

  int idAt(int index) => _data.getInt64(_header + index * _row, Endian.little);

  /// Every id in the list, in order.
  Iterable<int> get ids sync* {
    for (var i = 0; i < length; i++) {
      yield idAt(i);
    }
  }

  /// Position of the item with this id, or -1.
  int indexOfId(int id) {
    for (var i = 0; i < length; i++) {
      if (idAt(i) == id) return i;
    }
    return -1;
  }

  MediaItem operator [](int index) {
    final cached = _cache[index];
    if (cached != null) return cached;
    final o = _header + index * _row;
    final nameOff = _data.getUint32(o + 36, Endian.little);
    final nameLen = _data.getUint16(o + 40, Endian.little);
    final start = _data.offsetInBytes + _strings + nameOff;
    final item = MediaItem(
      id: _data.getInt64(o, Endian.little),
      mtime: _data.getInt64(o + 8, Endian.little),
      size: _data.getInt64(o + 16, Endian.little),
      width: _data.getUint32(o + 24, Endian.little),
      height: _data.getUint32(o + 28, Endian.little),
      durationMs: _data.getUint32(o + 32, Endian.little),
      name: utf8.decode(Uint8List.view(_data.buffer, start, nameLen)),
      // The kind (1 a video), its top bit set when the file carries
      // generation data.
      isVideo: (_data.getUint8(o + 42) & 0x7f) == 1,
      generated: (_data.getUint8(o + 42) & 0x80) != 0,
      rating: _data.getUint8(o + 43) & 7,
      flag: Flag.fromIndex((_data.getUint8(o + 43) >> 3) & 3),
      audience: _data.getUint8(o + 43) >> 5,
      dir: _dirs[_data.getUint32(o + 44, Endian.little)],
    );
    _cache[index] = item;
    return item;
  }
}

/// A picture's keep-or-reject flag.
enum Flag {
  none,
  keep,
  reject;

  static Flag fromIndex(int i) => i == 1
      ? Flag.keep
      : i == 2
      ? Flag.reject
      : Flag.none;

  static Flag parse(String? name) => switch (name) {
    'keep' => Flag.keep,
    'reject' => Flag.reject,
    _ => Flag.none,
  };

  /// As the core takes it.
  String get word => switch (this) {
    Flag.none => 'none',
    Flag.keep => 'keep',
    Flag.reject => 'reject',
  };

  String get label => switch (this) {
    Flag.none => 'Not flagged',
    Flag.keep => 'Keep',
    Flag.reject => 'Reject',
  };
}

/// What the user has said about a picture: stars, a flag, and the
/// collections it is in. Kept in a small file in the picture's own folder.
class Note {
  const Note({
    this.rating = 0,
    this.flag = Flag.none,
    this.collections = const [],
  });
  final int rating;
  final Flag flag;
  final List<String> collections;

  static const Note empty = Note();

  factory Note.fromJson(Object? j) {
    if (j is! Map) return empty;
    return Note(
      rating: (j['rating'] as num?)?.toInt() ?? 0,
      flag: Flag.parse(j['flag'] as String?),
      collections: [
        for (final c in (j['collections'] as List? ?? const []))
          if (c is String) c,
      ],
    );
  }
}

class ModelRef {
  const ModelRef(this.kind, this.name, this.hash);
  final String kind;
  final String name;
  final String hash;
}

class LoraRef {
  const LoraRef(this.name, this.weight, this.weightClip, this.hash);
  final String name;
  final double? weight;
  final double? weightClip;
  final String hash;

  /// `<lora:name:weight>`, ready to paste into a prompt box.
  String get tag {
    var stem = name.split(RegExp(r'[/\\]')).last;
    final dot = stem.lastIndexOf('.');
    if (dot > 0) stem = stem.substring(0, dot);
    return '<lora:$stem:${formatNumber(weight ?? 1)}>';
  }
}

/// One character of a NovelAI V4+ prompt: its own caption, and where in
/// the picture it stands (0..1 across and down) when that was set.
class CharacterPrompt {
  const CharacterPrompt(this.prompt, this.negative, this.x, this.y);
  final String prompt;
  final String negative;
  final double? x;
  final double? y;

  /// Where it stands, in words: "left", "right, top"; empty if not set.
  String get place {
    final across = x;
    final down = y;
    if (across == null || down == null) return '';
    final h = across < 0.4 ? 'left' : (across > 0.6 ? 'right' : 'centre');
    final v = down < 0.4 ? 'top' : (down > 0.6 ? 'bottom' : '');
    return v.isEmpty ? h : '$h, $v';
  }
}

class GraphNode {
  const GraphNode(this.id, this.type, this.title, this.inputs);
  final String id;
  final String type;
  final String title;
  final List<MapEntry<String, String>> inputs;
}

String formatNumber(double v) {
  if (v == v.roundToDouble() && v.abs() < 1e15) return v.toInt().toString();
  var s = v.toStringAsFixed(4);
  s = s.replaceFirst(RegExp(r'0+$'), '');
  return s.endsWith('.') ? s.substring(0, s.length - 1) : s;
}

List<MapEntry<String, String>> _pairs(Object? raw) {
  if (raw is! List) return const [];
  final out = <MapEntry<String, String>>[];
  for (final p in raw) {
    if (p is List && p.length == 2) {
      out.add(MapEntry(p[0].toString(), p[1].toString()));
    }
  }
  return out;
}

/// Generation metadata for one file, as parsed by the core.
/// Named values under a heading, in the order to show them.
class FieldGroup {
  const FieldGroup(this.name, this.fields);
  final String name;
  final List<MapEntry<String, String>> fields;
}

/// What a photo editor says about a picture no generator made.
class PhotoInfo {
  const PhotoInfo({required this.shot, required this.groups, required this.tags, required this.hasExif});

  factory PhotoInfo.fromJson(Map<String, dynamic> j) {
    List<FieldGroup> groups(Object? v) => [
      for (final g in (v as List? ?? const []))
        if (g is Map) FieldGroup(g['name'] as String? ?? '', _pairs(g['fields'])),
    ];
    return PhotoInfo(
      shot: _pairs(j['shot']),
      groups: groups(j['groups']),
      tags: groups(j['tags']),
      hasExif: j['exif'] == true,
    );
  }

  /// The exposure at a glance: shutter, aperture, ISO, focal length.
  final List<MapEntry<String, String>> shot;

  /// Camera, Exposure, Date, Description, Location and Image, those with
  /// anything in them.
  final List<FieldGroup> groups;

  /// Every EXIF, IPTC and XMP tag, by where the file keeps it.
  final List<FieldGroup> tags;

  final bool hasExif;

  /// All but the full tag list, as plain text, for "copy all".
  String summary() => [
    for (final f in shot) '${f.key}: ${f.value}',
    for (final g in groups)
      for (final f in g.fields) '${f.key}: ${f.value}',
  ].join('\n');
}

class GenInfo {
  GenInfo({
    required this.source,
    required this.prompt,
    required this.negative,
    required this.seed,
    required this.model,
    required this.models,
    required this.loras,
    required this.params,
    required this.nodes,
    required this.raw,
    required this.width,
    required this.height,
    required this.durationMs,
    this.characters = const [],
    this.serverPrompt = '',
    this.serverNegative = '',
    this.photo,
  });

  final String source;
  final String prompt;
  final String negative;
  final String seed;
  final String model;
  final List<ModelRef> models;
  final List<LoraRef> loras;
  final List<MapEntry<String, String>> params;
  final List<GraphNode> nodes;

  /// The text blobs exactly as stored in the file (workflow JSON and so on).
  final List<MapEntry<String, String>> raw;
  final int width;
  final int height;
  final int durationMs;

  /// NovelAI V4+: each character's own prompt, beside the base [prompt].
  final List<CharacterPrompt> characters;

  /// The prompt and negative as other programs' servers read them, where
  /// the maker's own syntax differs (NovelAI's emphasis and characters);
  /// empty when [prompt] and [negative] serve as they are.
  final String serverPrompt;
  final String serverNegative;

  /// The camera, exposure and file details of a picture with no generation
  /// data; null for a generated one, and for videos.
  final PhotoInfo? photo;

  bool get hasGeneration => source.isNotEmpty;

  /// The prompt with every character's caption after it, as search keeps
  /// it: what "show only images with this prompt" has to match.
  String get wholePrompt => [
    prompt,
    for (final c in characters)
      if (c.prompt.isNotEmpty) c.prompt,
  ].join('\n');

  /// This recipe as another program's server takes it: NovelAI's prompt
  /// converted (characters folded in, emphasis as `(words:1.1)`); any
  /// other unchanged.
  GenInfo forServer() {
    if (serverPrompt.isEmpty && serverNegative.isEmpty && characters.isEmpty) return this;
    return GenInfo(
      source: source,
      prompt: serverPrompt.isEmpty ? prompt : serverPrompt,
      negative: serverNegative.isEmpty ? negative : serverNegative,
      seed: seed,
      model: model,
      models: models,
      loras: loras,
      params: params,
      nodes: nodes,
      raw: raw,
      width: width,
      height: height,
      durationMs: durationMs,
    );
  }

  factory GenInfo.fromJson(Map<String, dynamic> j) {
    double? num_(Object? v) => v is num ? v.toDouble() : null;
    return GenInfo(
      source: j['source'] as String? ?? '',
      prompt: j['prompt'] as String? ?? '',
      negative: j['negative'] as String? ?? '',
      seed: j['seed'] as String? ?? '',
      model: j['model'] as String? ?? '',
      models: [
        for (final m in (j['models'] as List? ?? const []))
          if (m is Map)
            ModelRef(
              m['kind'] as String? ?? '',
              m['name'] as String? ?? '',
              m['hash'] as String? ?? '',
            ),
      ],
      loras: [
        for (final l in (j['loras'] as List? ?? const []))
          if (l is Map)
            LoraRef(
              l['name'] as String? ?? '',
              num_(l['weight']),
              num_(l['weight_clip']),
              l['hash'] as String? ?? '',
            ),
      ],
      params: _pairs(j['params']),
      nodes: [
        for (final n in (j['nodes'] as List? ?? const []))
          if (n is Map)
            GraphNode(
              n['id']?.toString() ?? '',
              n['class'] as String? ?? '',
              n['title'] as String? ?? '',
              _pairs(n['inputs']),
            ),
      ],
      raw: _pairs(j['raw']),
      width: (j['width'] as num?)?.toInt() ?? 0,
      height: (j['height'] as num?)?.toInt() ?? 0,
      durationMs: (j['duration_ms'] as num?)?.toInt() ?? 0,
      characters: [
        for (final c in (j['characters'] as List? ?? const []))
          if (c is Map)
            CharacterPrompt(
              c['prompt'] as String? ?? '',
              c['negative'] as String? ?? '',
              num_(c['x']),
              num_(c['y']),
            ),
      ],
      serverPrompt: j['server_prompt'] as String? ?? '',
      serverNegative: j['server_negative'] as String? ?? '',
      photo: j['photo'] is Map<String, dynamic> ? PhotoInfo.fromJson(j['photo'] as Map<String, dynamic>) : null,
    );
  }

  /// As [GenInfo.fromJson] reads it back: to keep a recipe on disk until
  /// the server it is for is online again.
  Map<String, Object?> toJson() {
    List<List<String>> pairs(List<MapEntry<String, String>> list) => [
      for (final e in list) [e.key, e.value],
    ];
    return {
      'source': source,
      'prompt': prompt,
      'negative': negative,
      'seed': seed,
      'model': model,
      'models': [
        for (final m in models) {'kind': m.kind, 'name': m.name, 'hash': m.hash},
      ],
      'loras': [
        for (final l in loras) {'name': l.name, 'weight': l.weight, 'weight_clip': l.weightClip, 'hash': l.hash},
      ],
      'params': pairs(params),
      'nodes': [
        for (final n in nodes) {'id': n.id, 'class': n.type, 'title': n.title, 'inputs': pairs(n.inputs)},
      ],
      'raw': pairs(raw),
      'width': width,
      'height': height,
      'duration_ms': durationMs,
      if (characters.isNotEmpty)
        'characters': [
          for (final c in characters) {'prompt': c.prompt, 'negative': c.negative, 'x': c.x, 'y': c.y},
        ],
      if (serverPrompt.isNotEmpty) 'server_prompt': serverPrompt,
      if (serverNegative.isNotEmpty) 'server_negative': serverNegative,
    };
  }

  static String sourceLabel(String source) => switch (source) {
    'comfyui' => 'ComfyUI',
    'invokeai' => 'InvokeAI',
    'a1111' => 'A1111',
    'forge' => 'Forge',
    'swarmui' => 'SwarmUI',
    'fooocus' => 'Fooocus',
    'novelai' => 'NovelAI',
    '' => '',
    _ => source,
  };

  /// Everything, as plain text, for "copy all".
  String summary() {
    final b = StringBuffer();
    if (prompt.isNotEmpty) b.writeln('Prompt: $prompt');
    for (final (i, c) in characters.indexed) {
      final where = c.place.isEmpty ? '' : ' (${c.place})';
      if (c.prompt.isNotEmpty) b.writeln('Character ${i + 1}$where: ${c.prompt}');
      if (c.negative.isNotEmpty) b.writeln('Character ${i + 1} negative: ${c.negative}');
    }
    if (negative.isNotEmpty) b.writeln('Negative prompt: $negative');
    if (seed.isNotEmpty) b.writeln('Seed: $seed');
    if (model.isNotEmpty) b.writeln('Model: $model');
    for (final m in models) {
      if (m.name != model) b.writeln('${kindLabel(m.kind)}: ${m.name}');
    }
    if (loras.isNotEmpty) {
      b.writeln(
        'LoRAs: ${loras.map((l) => l.weight == null ? l.name : '${l.name} (${formatNumber(l.weight!)})').join(', ')}',
      );
    }
    for (final p in params) {
      b.writeln('${p.key}: ${p.value}');
    }
    return b.toString().trimRight();
  }

  static String kindLabel(String kind) => switch (kind) {
    'checkpoint' => 'Checkpoint',
    'unet' => 'Diffusion model',
    'vae' => 'VAE',
    'clip' => 'Text encoder',
    'clip_vision' => 'CLIP vision',
    'controlnet' => 'ControlNet',
    'upscaler' => 'Upscaler',
    'refiner' => 'Refiner',
    'ipadapter' => 'IP-Adapter',
    't2i_adapter' => 'T2I adapter',
    'hypernetwork' => 'Hypernetwork',
    'style_model' => 'Style model',
    'model' => 'Model',
    _ =>
      kind.isEmpty
          ? 'Model'
          : '${kind[0].toUpperCase()}${kind.substring(1).replaceAll('_', ' ')}',
  };
}

String formatBytes(int bytes) {
  if (bytes < 1024) return '$bytes B';
  if (bytes < 1024 * 1024) return '${(bytes / 1024).toStringAsFixed(0)} KB';
  if (bytes < 1024 * 1024 * 1024) {
    return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
  }
  return '${(bytes / (1024 * 1024 * 1024)).toStringAsFixed(2)} GB';
}

String formatDuration(int ms) {
  final s = (ms / 1000).round();
  final m = s ~/ 60;
  return '$m:${(s % 60).toString().padLeft(2, '0')}';
}

String formatDate(int mtimeMs) {
  final d = DateTime.fromMillisecondsSinceEpoch(mtimeMs);
  String two(int v) => v.toString().padLeft(2, '0');
  return '${d.year}-${two(d.month)}-${two(d.day)} ${two(d.hour)}:${two(d.minute)}';
}

/// A search term that matches [value] as a whole rather than in part:
/// `model:="flux dev"`, `seed:=42`.
String exactTerm(String field, String value) => anyOfTerm(field, [value]);

/// A search term that matches any of [values] as a whole:
/// `model:="flux dev|sdxl"`. Prompts are taken whole, `|` and all.
String anyOfTerm(String field, Iterable<String> values) {
  final clean = [
    for (final v in values)
      v.replaceAll('"', '').replaceAll(RegExp(r'\s+'), ' ').trim(),
  ].where((v) => v.isNotEmpty).join('|');
  return clean.contains(' ') ? '$field:="$clean"' : '$field:=$clean';
}

/// One whitespace-separated term of a search, as typed: quotes and all.
/// Splits the way the core does, so a quoted phrase stays one term.
List<String> splitTerms(String text) {
  final out = <String>[];
  final b = StringBuffer();
  var quoted = false;
  for (final rune in text.runes) {
    final c = String.fromCharCode(rune);
    if (c == '"') quoted = !quoted;
    if (!quoted && c.trim().isEmpty) {
      if (b.isNotEmpty) out.add(b.toString());
      b.clear();
      continue;
    }
    b.write(c);
  }
  if (b.isNotEmpty) out.add(b.toString());
  return out;
}

/// A search term split into its field, whether it is exact (`:=`), and its
/// value without quotes. Field is empty for a plain word.
({bool negate, String field, bool exact, String value}) parseTerm(
  String term,
) {
  var t = term;
  var negate = false;
  if (t.length > 1 && t.startsWith('-')) {
    negate = true;
    t = t.substring(1);
  }
  final m = RegExp(r'^([a-zA-Z]+):(=?)(.*)$').firstMatch(t);
  if (m == null) {
    return (negate: negate, field: '', exact: false, value: t.replaceAll('"', ''));
  }
  return (
    negate: negate,
    field: m.group(1)!.toLowerCase(),
    exact: m.group(2) == '=',
    value: m.group(3)!.replaceAll('"', ''),
  );
}

/// One model, LoRA, setting or word, and how many images use it.
/// One image standing for a model or LoRA in the usage page.
class UsageSample {
  const UsageSample(this.path, this.mtime, this.size, this.rating);
  final String path;
  final int mtime;
  final int size;
  final int rating;

  /// Enough of a [MediaItem] to ask for its thumbnail.
  MediaItem get item {
    final slash = path.lastIndexOf('/');
    return MediaItem(
      id: path.hashCode,
      dir: slash <= 0 ? '/' : path.substring(0, slash),
      name: path.substring(slash + 1),
      isVideo: false,
      width: 0,
      height: 0,
      mtime: mtime,
      size: size,
      durationMs: 0,
      rating: rating,
    );
  }
}

class UsageItem {
  const UsageItem(
    this.value,
    this.count,
    this.role,
    this.trend, {
    this.rated = 0,
    this.stars = 0,
    this.keeps = 0,
    this.rejects = 0,
    this.samples = const [],
  });
  final String value;
  final int count;

  /// How many of its images are rated, and their stars added up; how many
  /// are flagged keep and reject.
  final int rated;
  final int stars;
  final int keeps;
  final int rejects;

  /// Its best rated images (models and LoRAs).
  final List<UsageSample> samples;

  double get averageRating => rated == 0 ? 0 : stars / rated;

  /// For supporting models, what they were used as (vae, clip, ...).
  final String role;

  /// The count spread over the folder's time span, oldest first.
  final List<int> trend;
}

/// The values of one kind, most used first.
class UsageGroup {
  const UsageGroup(this.kind, this.distinct, this.items);

  /// model | lora | aux | sampler | scheduler | steps | cfg | size | source | word
  final String kind;

  /// How many different values there are; [items] holds the most used.
  final int distinct;
  final List<UsageItem> items;

  String get title => switch (kind) {
    'model' => 'Models',
    'lora' => 'LoRAs',
    'aux' => 'Other models',
    'sampler' => 'Samplers',
    'scheduler' => 'Schedulers',
    'steps' => 'Steps',
    'cfg' => 'CFG',
    'size' => 'Sizes',
    'source' => 'Made with',
    'word' => 'Prompt words',
    'prompt' => 'Prompts',
    'rating' => 'Rating',
    'flag' => 'Flag',
    'collection' => 'Collections',
    _ => kind,
  };

  /// How [item] reads on screen.
  String label(UsageItem item) => switch (kind) {
    'source' => GenInfo.sourceLabel(item.value),
    'size' => item.value.replaceFirst('x', ' × '),
    'rating' => item.value == '0'
        ? 'Not rated'
        : '★' * (int.tryParse(item.value) ?? 0),
    'flag' => Flag.parse(item.value).label,
    _ => item.value,
  };

  /// The search that shows the images counted under [item].
  String queryFor(UsageItem item) => switch (kind) {
    'aux' => exactTerm('model', item.value),
    'word' => exactTerm('prompt', item.value),
    'prompt' => exactTerm('fullprompt', item.value),
    'rating' => 'rating:${item.value}',
    'flag' => 'flag:${item.value}',
    'source' => 'source:${item.value}',
    _ => exactTerm(kind, item.value),
  };
}

/// One bar of the usage timeline.
class TimeBucket {
  const TimeBucket(this.label, this.query, this.count);

  /// The day or month it starts on: 2026-10-09, 2026-10, 2026.
  final String label;

  /// The search that shows its images.
  final String query;
  final int count;
}

/// What a folder's images were made with, and when, as counted by the core.
class UsageStats {
  const UsageStats({
    required this.total,
    required this.generated,
    required this.groups,
    required this.unit,
    required this.timeline,
  });

  final int total;

  /// Files that carry generation data.
  final int generated;
  final List<UsageGroup> groups;

  /// day | week | month | year
  final String unit;
  final List<TimeBucket> timeline;

  static const UsageStats empty = UsageStats(
    total: 0,
    generated: 0,
    groups: [],
    unit: 'day',
    timeline: [],
  );

  factory UsageStats.fromJson(Map<String, dynamic> j) {
    int number(Object? v) => v is num ? v.toInt() : 0;
    return UsageStats(
      total: number(j['total']),
      generated: number(j['generated']),
      unit: j['unit'] as String? ?? 'day',
      groups: [
        for (final g in (j['groups'] as List? ?? const []))
          if (g is Map)
            UsageGroup(g['kind'] as String? ?? '', number(g['distinct']), [
              for (final i in (g['items'] as List? ?? const []))
                if (i is Map)
                  UsageItem(
                    i['value'] as String? ?? '',
                    number(i['count']),
                    i['role'] as String? ?? '',
                    [for (final n in (i['trend'] as List? ?? const [])) number(n)],
                    rated: number(i['rated']),
                    stars: number(i['stars']),
                    keeps: number(i['keeps']),
                    rejects: number(i['rejects']),
                    samples: [
                      for (final s in (i['samples'] as List? ?? const []))
                        if (s is Map)
                          UsageSample(
                            s['path'] as String? ?? '',
                            number(s['mtime']),
                            number(s['size']),
                            number(s['rating']),
                          ),
                    ],
                  ),
            ]),
      ],
      timeline: [
        for (final b in (j['timeline'] as List? ?? const []))
          if (b is Map)
            TimeBucket(
              b['label'] as String? ?? '',
              b['query'] as String? ?? '',
              number(b['count']),
            ),
      ],
    );
  }
}

/// Where content search stands: whether its model is here, and how far the
/// current folder's pictures have been looked at.
class ContentStatus {
  const ContentStatus({
    this.known = false,
    this.installed = false,
    this.modelDir = '',
    this.source = '',
    this.files = const [],
    this.embedded = 0,
    this.total = 0,
    this.indexing = false,
    this.done = 0,
    this.todo = 0,
    this.error,
  });

  /// False until the core has been asked.
  final bool known;
  final bool installed;

  /// Where the model's files go, and where they come from.
  final String modelDir;
  final String source;

  /// (name, bytes) of each file of the model.
  final List<(String, int)> files;

  /// Pictures of the folder that have been looked at, out of how many.
  final int embedded;
  final int total;

  /// A pass over the folder is running: [done] of [todo] pictures so far.
  final bool indexing;
  final int done;
  final int todo;
  final String? error;

  int get downloadBytes => files.fold(0, (sum, file) => sum + file.$2);

  factory ContentStatus.fromJson(Map<String, dynamic> j) {
    int number(Object? v) => v is num ? v.toInt() : 0;
    return ContentStatus(
      known: true,
      installed: j['installed'] == true,
      modelDir: j['model_dir'] as String? ?? '',
      source: j['source'] as String? ?? '',
      files: [
        for (final f in (j['files'] as List? ?? const []))
          if (f is Map) (f['name'] as String? ?? '', number(f['bytes'])),
      ],
      embedded: number(j['embedded']),
      total: number(j['total']),
      indexing: j['indexing'] == true,
      done: number(j['done']),
      todo: number(j['todo']),
    );
  }

  ContentStatus copyWith({
    bool? installed,
    int? embedded,
    bool? indexing,
    int? done,
    int? todo,
    String? Function()? error,
  }) => ContentStatus(
    known: known,
    installed: installed ?? this.installed,
    modelDir: modelDir,
    source: source,
    files: files,
    embedded: embedded ?? this.embedded,
    total: total,
    indexing: indexing ?? this.indexing,
    done: done ?? this.done,
    todo: todo ?? this.todo,
    error: error == null ? this.error : error(),
  );
}

/// The file extension for a pasted picture of MIME type [type].
String extensionForType(String? type) => switch (type) {
      'image/jpeg' => 'jpg',
      'image/webp' => 'webp',
      'image/gif' => 'gif',
      'image/bmp' => 'bmp',
      'video/mp4' => 'mp4',
      'video/webm' => 'webm',
      'video/quicktime' => 'mov',
      _ => 'png',
    };

/// Normalize a filesystem path to use forward slashes (`/`) across all platforms,
/// stripping Windows extended-length verbatim prefixes (`\\?\`) and redundant
/// trailing slashes while preserving Unix root (`/`) and Windows drive roots (`C:/`).
String normalizePath(String raw) {
  var stripped = raw;
  if (stripped.startsWith(r'\\?\UNC\')) {
    stripped = '//${stripped.substring(8)}';
  } else if (stripped.startsWith(r'\\?\')) {
    stripped = stripped.substring(4);
  }
  var s = stripped.replaceAll(r'\', '/');
  if (s.length >= 2 && s[1] == ':' && RegExp(r'^[a-z]').hasMatch(s)) {
    s = '${s[0].toUpperCase()}${s.substring(1)}';
  }
  if (s.startsWith('/private/var/') || s == '/private/var') {
    s = s.substring(8);
  } else if (s.startsWith('/private/tmp/') || s == '/private/tmp') {
    s = s.substring(8);
  }
  while (s.length > 1 && s.endsWith('/')) {
    if (s.length == 3 && s[1] == ':' && RegExp(r'^[A-Za-z]').hasMatch(s)) {
      break;
    }
    s = s.substring(0, s.length - 1);
  }
  if (s.length == 2 && s[1] == ':' && RegExp(r'^[A-Za-z]').hasMatch(s)) {
    s = '$s/';
  }
  return s;
}

/// A path in [dir] for a file called [name] that doesn't exist yet:
/// `name.png`, then `name (2).png`, `name (3).png`, …
/// The folder [path] is in: everything before its last separator.
String parentDir(String path) {
  final cut = path.lastIndexOf(RegExp(r'[/\\]'));
  if (cut < 0) return '';
  if (cut == 0) return path.substring(0, 1);
  // Keep a drive's own slash: C:/
  if (cut == 2 && path[1] == ':') return path.substring(0, 3);
  return path.substring(0, cut);
}

/// What came of moving pictures into [dir]: each that went, as (where it
/// was, where it is now), and why any did not.
class MoveOutcome {
  const MoveOutcome(this.dir, this.moved, this.failed);
  final String dir;
  final List<(String, String)> moved;
  final List<String> failed;
}

String freeFileName(String dir, String name) {
  final sep = dir.contains('/') ? '/' : Platform.pathSeparator;
  final base = (dir.endsWith('/') || dir.endsWith(r'\')) ? dir : '$dir$sep';
  if (!File('$base$name').existsSync()) return '$base$name';
  final dot = name.lastIndexOf('.');
  final stem = dot > 0 ? name.substring(0, dot) : name;
  final ext = dot > 0 ? name.substring(dot) : '';
  for (var n = 2;; n++) {
    final candidate = '$base$stem ($n)$ext';
    if (!File(candidate).existsSync()) return candidate;
  }
}

/// How well a picture shows each part of its prompt, as content search's
/// model sees it.
class PromptCheck {
  const PromptCheck({required this.phrases, required this.seen, required this.checked});

  /// The prompt's phrases in order.
  final List<PhraseCheck> phrases;

  /// How many of the [checked] phrases were seen in the picture.
  final int seen;
  final int checked;

  /// The phrases that were looked for and not seen.
  List<PhraseCheck> get missing => [
    for (final p in phrases)
      if (p.checked && !p.seen) p,
  ];

  factory PromptCheck.fromJson(Map<String, dynamic> j) => PromptCheck(
    phrases: [
      for (final p in (j['phrases'] as List? ?? const []))
        if (p is Map<String, dynamic>) PhraseCheck.fromJson(p),
    ],
    seen: (j['seen'] as num?)?.toInt() ?? 0,
    checked: (j['checked'] as num?)?.toInt() ?? 0,
  );
}

/// One phrase of a prompt, and whether the picture shows it.
class PhraseCheck {
  const PhraseCheck({required this.text, required this.checked, this.seen = false, this.level = 0});
  final String text;

  /// False for a phrase that only asks for quality ("masterpiece", "8k"),
  /// which the model cannot see, so it is not looked for.
  final bool checked;
  final bool seen;

  /// How clearly it is seen: 1 or more is seen, and more is clearer.
  final double level;

  factory PhraseCheck.fromJson(Map<String, dynamic> j) => PhraseCheck(
    text: j['text'] as String? ?? '',
    checked: j['checked'] == true,
    seen: j['seen'] == true,
    level: (j['level'] as num?)?.toDouble() ?? 0,
  );
}

// ------------------------------------------------------------ artist tools

int _int(Object? v) => (v as num?)?.toInt() ?? 0;
double _double(Object? v) => (v as num?)?.toDouble() ?? 0;
List<Map<String, dynamic>> _maps(Object? v) => [
  for (final m in (v as List? ?? const []))
    if (m is Map<String, dynamic>) m,
];

/// One phrase offered for describing a picture.
class DescribedPhrase {
  const DescribedPhrase({required this.text, required this.level, required this.on});
  final String text;

  /// How clearly the model sees it (1 or more is clear).
  final double level;

  /// Whether it starts in the described prompt.
  final bool on;

  /// How sure, 0 to 1, for a bar.
  double get confidence => (level / 2).clamp(0.05, 1.0).toDouble();

  factory DescribedPhrase.fromJson(Map<String, dynamic> j) =>
      DescribedPhrase(text: j['text'] as String? ?? '', level: _double(j['level']), on: j['on'] == true);
}

/// A picture with no prompt of its own, described in groups of phrases:
/// subject, setting, style, light.
class Description {
  const Description(this.groups);
  final List<(String, List<DescribedPhrase>)> groups;

  /// The phrases that start switched in, as one prompt: subject, setting,
  /// style and light, in that order.
  String get prompt => [
    for (final (_, phrases) in groups)
      for (final p in phrases)
        if (p.on) p.text,
  ].join(', ');

  factory Description.fromJson(Map<String, dynamic> j) => Description([
    for (final g in _maps(j['groups'])) (g['name'] as String? ?? '', [for (final p in _maps(g['phrases'])) DescribedPhrase.fromJson(p)]),
  ]);
}

/// One phrase or setting range on the What Works page.
class WorksItem {
  const WorksItem({
    required this.label,
    required this.kind,
    required this.keep,
    required this.reject,
    required this.judged,
    required this.few,
    required this.query,
    required this.samples,
  });
  final String label;

  /// phrase | cfg | steps | lora | sampler
  final String kind;

  /// The share of liked and of disliked pictures it turns up in, 0 to 1.
  final double keep;
  final double reject;

  /// Judged pictures with it.
  final int judged;

  /// Too few pictures to trust.
  final bool few;

  /// The search that shows its pictures.
  final String query;
  final List<UsageSample> samples;

  factory WorksItem.fromJson(Map<String, dynamic> j) => WorksItem(
    label: j['label'] as String? ?? '',
    kind: j['kind'] as String? ?? 'phrase',
    keep: _double(j['keep']),
    reject: _double(j['reject']),
    judged: _int(j['judged']),
    few: j['few'] == true,
    query: j['query'] as String? ?? '',
    samples: [
      for (final s in _maps(j['samples']))
        UsageSample(s['path'] as String? ?? '', _int(s['mtime']), _int(s['size']), _int(s['rating'])),
    ],
  );
}

/// What the user's ratings say works: phrases common among liked
/// pictures, among disliked ones, and settings that set them apart.
class WorksStats {
  const WorksStats({
    required this.liked,
    required this.disliked,
    required this.model,
    required this.models,
    required this.keep,
    required this.reject,
    required this.settings,
  });
  final int liked;
  final int disliked;

  /// The model it is narrowed to (its index key), or empty for all.
  final String model;

  /// The models there are to narrow it to: (key, label, pictures).
  final List<(String, String, int)> models;
  final List<WorksItem> keep;
  final List<WorksItem> reject;
  final List<WorksItem> settings;

  bool get isEmpty => keep.isEmpty && reject.isEmpty && settings.isEmpty;

  factory WorksStats.fromJson(Map<String, dynamic> j) {
    List<WorksItem> group(String kind) => [
      for (final g in _maps(j['groups']))
        if (g['kind'] == kind)
          for (final i in _maps(g['items'])) WorksItem.fromJson(i),
    ];
    return WorksStats(
      liked: _int(j['liked']),
      disliked: _int(j['disliked']),
      model: j['model'] as String? ?? '',
      models: [for (final m in _maps(j['models'])) (m['key'] as String? ?? '', m['label'] as String? ?? '', _int(m['count']))],
      keep: group('keep'),
      reject: group('reject'),
      settings: group('settings'),
    );
  }
}

/// One change Prompt Doctor suggests.
class Suggestion {
  const Suggestion({required this.kind, required this.phrases, this.reason = '', this.weight, this.keep = 0, this.reject = 0});

  /// missed (weight it up) | remove | add
  final String kind;
  final List<String> phrases;

  /// no_difference | in_rejects | in_keepers, for remove and add.
  final String reason;
  final double? weight;
  final double keep;
  final double reject;

  factory Suggestion.fromJson(Map<String, dynamic> j) => Suggestion(
    kind: j['kind'] as String? ?? '',
    phrases: [for (final p in (j['phrases'] as List? ?? const [])) '$p'],
    reason: j['reason'] as String? ?? '',
    weight: (j['weight'] as num?)?.toDouble(),
    keep: _double(j['keep']),
    reject: _double(j['reject']),
  );
}

/// Prompt Doctor's advice for one prompt.
class Advice {
  const Advice({required this.suggestions, required this.modelLabel, required this.checked});
  final List<Suggestion> suggestions;

  /// The model the ratings were narrowed to, or empty when all were used.
  final String modelLabel;

  /// Whether the picture was checked against its prompt.
  final bool checked;

  factory Advice.fromJson(Map<String, dynamic> j) => Advice(
    suggestions: [for (final s in _maps(j['suggestions'])) Suggestion.fromJson(s)],
    modelLabel: j['model_label'] as String? ?? '',
    checked: j['checked'] == true,
  );
}

/// Where in a picture a phrase fits: [grid] × [grid] values, 0 to 1, row
/// by row from the top.
class HeatMap {
  const HeatMap(this.grid, this.values, this.level);
  final int grid;
  final List<double> values;

  /// How clearly the whole picture shows the phrase, if known.
  final double? level;

  double at(int x, int y) => values[y * grid + x];

  factory HeatMap.fromJson(Map<String, dynamic> j) => HeatMap(
    _int(j['grid']),
    [for (final v in (j['heat'] as List? ?? const [])) (v as num).toDouble()],
    (j['level'] as num?)?.toDouble(),
  );
}

/// One phrase of a bred prompt and the parent it came from (null: new).
class BredPhrase {
  const BredPhrase(this.text, this.from);
  final String text;
  final int? from;
}

/// One recipe Breed proposes.
/// What breeding gave: the new recipes, likeliest liked first, and
/// whether their likely stars could be told.
class BreedResult {
  const BreedResult({required this.children, required this.likely, this.judged = 0, this.seen = 0});
  final List<BredChild> children;

  /// 'ok'; or why there are no likely stars: 'no_model' (content search is
  /// not installed), 'none_judged' (nothing rated or flagged yet),
  /// 'not_seen' (rated, but content search has not looked at them yet), or
  /// 'error: …'.
  final String likely;

  /// How many pictures are rated or flagged, and how many of them content
  /// search has looked at.
  final int judged;
  final int seen;

  bool get rated => likely == 'ok';
}

class BredChild {
  const BredChild({required this.base, required this.prompt, required this.phrases, required this.loras, this.steps, this.cfg, this.stars});

  /// The parent whose recipe it is made on.
  final int base;
  final String prompt;
  final List<BredPhrase> phrases;
  final List<(String, double)> loras;
  final int? steps;
  final double? cfg;

  /// How the user would likely rate it, 1 to 5, when there is a guess.
  final double? stars;

  factory BredChild.fromJson(Map<String, dynamic> j) => BredChild(
    base: _int(j['base']),
    prompt: j['prompt'] as String? ?? '',
    phrases: [for (final p in _maps(j['phrases'])) BredPhrase(p['text'] as String? ?? '', (p['from'] as num?)?.toInt())],
    loras: [for (final l in _maps(j['loras'])) (l['name'] as String? ?? '', _double(l['weight']))],
    steps: (j['steps'] as num?)?.round(),
    cfg: (j['cfg'] as num?)?.toDouble(),
    stars: (j['stars'] as num?)?.toDouble(),
  );
}

/// A group of near-duplicates, with the one to keep and why.
class DuplicateGroup {
  const DuplicateGroup({required this.paths, required this.best, this.rated, this.kept = false, this.likely, this.seen, this.checked, this.sharpest = false});
  final List<String> paths;
  final int best;
  final int? rated;
  final bool kept;
  final double? likely;
  final int? seen;
  final int? checked;
  final bool sharpest;

  String get bestPath => paths[best.clamp(0, paths.length - 1)];

  /// Why the best one was picked, in a few words.
  String get why => [
    if (rated != null) 'rated $rated ${rated == 1 ? 'star' : 'stars'}' else if (likely != null) 'likely ${likely!.toStringAsFixed(1)} stars',
    if (kept) 'kept',
    if (seen != null && checked != null && checked! > 0) '$seen of $checked phrases seen',
    if (sharpest) 'sharpest',
  ].join(' · ');

  factory DuplicateGroup.fromJson(Map<String, dynamic> j) {
    final why = j['why'] is Map<String, dynamic> ? j['why'] as Map<String, dynamic> : const <String, dynamic>{};
    return DuplicateGroup(
      paths: [for (final p in (j['paths'] as List? ?? const [])) '$p'],
      best: _int(j['best']),
      rated: (why['rated'] as num?)?.toInt(),
      kept: why['kept'] == true,
      likely: (why['likely'] as num?)?.toDouble(),
      seen: (why['seen'] as num?)?.toInt(),
      checked: (why['checked'] as num?)?.toInt(),
      sharpest: why['sharpest'] == true,
    );
  }
}
