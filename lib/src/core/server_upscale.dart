/// A hires fix done wholly on the server, as InvokeAI's own Upscale tab
/// does it: the original goes up as it is, and the server enlarges it with
/// an upscale model, sharpens it, fits it to the size asked, encodes it in
/// tiles, redraws all of it in one pass with the picture's own model,
/// LoRAs, prompt and seed, and decodes it in tiles.
///
/// One pass over the whole picture keeps its strokes and texture of a piece
/// across it, which a picture redrawn tile by tile cannot; the tiled VAE
/// keeps the memory that takes within reach of an ordinary graphics card.
library;

import 'backends.dart' show BackendException;
import 'recipe_graphs.dart' show modelKey;

/// What the server does to the picture before redrawing it.
class ServerUpscale {
  const ServerUpscale({this.model = '', required this.scale});

  /// The server's upscale model to enlarge with, by name; empty for the
  /// best it has (see [pickUpscaler]).
  final String model;

  /// How many times larger than the picture sent the redraw is.
  final double scale;
}

/// The servers that can do a hires fix this way.
const Set<String> serverUpscaleKinds = {'invokeai', 'comfyui'};

/// Sharpening between the upscale and the redraw, as InvokeAI's Upscale tab
/// does it: crisp edges give a light redraw more to hold on to.
const double serverSharpenRadius = 2;
const double serverSharpenPercent = 60;

/// Tile side for encoding and decoding: the redraw is one pass, but the
/// VAE goes in tiles so a large picture fits in memory.
const int serverVaeTile = 1024;

/// Upscale models in the order a hires fix prefers them, by [modelKey]:
/// the full Real-ESRGAN first, the one InvokeAI's Upscale tab suggests.
const List<String> preferredUpscalers = [
  'realesrgan_x4plus',
  '4x-ultrasharp',
  '4x_nmkd-siax_200k',
  'realesrgan_x2plus',
];

/// Which of [installed] to upscale with: [wanted] when it is there (by
/// [modelKey]), else the first of [preferredUpscalers] there, else any 4×
/// model, else the first. Null when there are none.
String? pickUpscaler(List<String> installed, [String wanted = '']) {
  if (installed.isEmpty) return null;
  String? find(String key) {
    for (final name in installed) {
      if (modelKey(name) == key) return name;
    }
    return null;
  }

  if (wanted.trim().isNotEmpty) {
    final found = find(modelKey(wanted));
    if (found != null) return found;
  }
  for (final key in preferredUpscalers) {
    final found = find(key);
    if (found != null) return found;
  }
  for (final name in installed) {
    if (upscalerFactor(name) == 4) return name;
  }
  return installed.first;
}

/// How many times larger an upscale model makes a picture, by its name
/// (`RealESRGAN_x4plus`, `4x-UltraSharp`, `2xNomosUni`); 4 when the name
/// does not say, as most are.
int upscalerFactor(String name) {
  final key = modelKey(name);
  final m = RegExp(r'(?:^|[^0-9a-z])([1-8])x|x([1-8])(?:[^0-9]|$)').firstMatch(key);
  final digit = m?.group(1) ?? m?.group(2);
  final f = int.tryParse(digit ?? '');
  return f == null || f < 1 ? 4 : f;
}

/// How many runs of a [factor]× model it takes to reach [scale]× (at least
/// one, at most three); the last resize makes up the rest.
int upscalePasses(int factor, double scale) {
  if (factor <= 1) return 1;
  var passes = 1;
  var reached = factor.toDouble();
  while (reached < scale - 1e-6 && passes < 3) {
    passes++;
    reached *= factor;
  }
  return passes;
}

// ------------------------------------------------------------ InvokeAI

/// The image-to-latents nodes InvokeAI can run in tiles, and their decoders.
const Set<String> _invokeTiled = {'i2l', 'l2i', 'qwen_image_i2l', 'qwen_image_l2i'};

/// Make an InvokeAI graph that already starts from the uploaded picture
/// [image] (see `invokeImageToImage` and `invokeGraph`'s init) upscale it
/// on the server first: [image] enlarged [scale]× with [model] (the
/// upscale model's identifier), sharpened, fitted to [width] × [height],
/// and only then encoded. The denoise step draws at that size, and the
/// encoder and decoder run in tiles where InvokeAI offers it.
///
/// Throws a [BackendException] for a graph with no encoder taking [image].
void invokeServerUpscale(
  Map<String, dynamic> graph, {
  required String image,
  required Map<String, dynamic> model,
  required double scale,
  required int width,
  required int height,
}) {
  final nodes = graph['nodes'];
  final edges = graph['edges'];
  if (nodes is! Map<String, dynamic> || edges is! List) {
    throw BackendException('This picture\'s InvokeAI graph is not one this app can read.');
  }
  String type(String id) => '${(nodes[id] as Map?)?['type'] ?? ''}';
  Map? source(String node, String field) {
    for (final e in edges) {
      if (e is Map && (e['destination'] as Map?)?['node_id'] == node && (e['destination'] as Map?)?['field'] == field) {
        return e['source'] as Map?;
      }
    }
    return null;
  }

  final encoder = [
    for (final MapEntry(:key, :value) in nodes.entries)
      if (value is Map &&
          RegExp(r'(^|_)i2l$|_vae_encode$').hasMatch(type(key)) &&
          (value['image'] as Map?)?['image_name'] == image)
        key,
  ].firstOrNull;
  if (encoder == null) {
    throw BackendException('This InvokeAI graph does not encode the picture it was given, so the server cannot upscale it first.');
  }

  void node(String id, Map<String, dynamic> fields) =>
      nodes[id] = {'id': id, 'is_intermediate': true, 'use_cache': false, ...fields};
  void edge(String from, String out, String to, String field) => edges.add({
        'source': {'node_id': from, 'field': out},
        'destination': {'node_id': to, 'field': field},
      });

  node('generativeview_upscale', {
    'type': 'spandrel_image_to_image_autoscale',
    'image': {'image_name': image},
    'image_to_image_model': model,
    'tile_size': 512,
    'scale': scale,
    'fit_to_multiple_of_8': true,
  });
  node('generativeview_sharpen', {
    'type': 'unsharp_mask',
    'radius': serverSharpenRadius,
    'strength': serverSharpenPercent,
  });
  node('generativeview_fit', {
    'type': 'img_resize',
    'width': width,
    'height': height,
    'resample_mode': 'bicubic',
  });
  edge('generativeview_upscale', 'image', 'generativeview_sharpen', 'image');
  edge('generativeview_sharpen', 'image', 'generativeview_fit', 'image');
  edge('generativeview_fit', 'image', encoder, 'image');
  (nodes[encoder] as Map).remove('image');

  // The denoise step it feeds draws at the new size, and what decodes that.
  String? denoise;
  for (final e in edges) {
    if (e is Map && (e['source'] as Map?)?['node_id'] == encoder && (e['destination'] as Map?)?['field'] == 'latents') {
      final to = '${(e['destination'] as Map)['node_id']}';
      if (type(to).contains('denoise')) denoise = to;
    }
  }
  final decoders = <String>[];
  if (denoise != null) {
    final step = nodes[denoise] as Map;
    if (step.containsKey('width')) step['width'] = width;
    if (step.containsKey('height')) step['height'] = height;
    for (final id in nodes.keys) {
      if (RegExp(r'(^|_)l2i$|_vae_decode$').hasMatch(type(id)) && source(id, 'latents')?['node_id'] == denoise) {
        decoders.add(id);
      }
    }
  }
  for (final id in [encoder, ...decoders]) {
    if (_invokeTiled.contains(type(id))) {
      final n = nodes[id] as Map;
      n['tiled'] = true;
      n['tile_size'] = serverVaeTile;
    }
  }
}

// ------------------------------------------------------------ ComfyUI

/// Make a ComfyUI API graph that already starts from the uploaded picture
/// [image] (see `comfyImageToImage`) upscale it on the server first: loaded,
/// enlarged with the upscale model [model] (as many runs as it takes to
/// reach [scale]×), sharpened, scaled to [width] × [height], and encoded in
/// tiles; every plain VAE Decode decodes in tiles too.
///
/// Throws a [BackendException] for a graph that does not load [image].
void comfyServerUpscale(
  Map<String, dynamic> graph, {
  required String image,
  required String model,
  required double scale,
  required int width,
  required int height,
}) {
  String type(Object? node) => node is Map ? '${node['class_type'] ?? ''}' : '';
  Map<String, dynamic> inputs(Object? node) =>
      node is Map<String, dynamic> ? (node['inputs'] as Map<String, dynamic>? ?? <String, dynamic>{}) : <String, dynamic>{};
  bool from(Object? v, String id) => v is List && v.length == 2 && '${v[0]}' == id;

  final load = [
    for (final e in graph.entries)
      if (type(e.value) == 'LoadImage' && inputs(e.value)['image'] == image) e.key,
  ].firstOrNull;
  final encoders = [
    for (final e in graph.entries)
      if (type(e.value) == 'VAEEncode' && load != null && from(inputs(e.value)['pixels'], load)) e.key,
  ];
  if (load == null || encoders.isEmpty) {
    throw BackendException('This workflow does not encode the picture it was given, so the server cannot upscale it first.');
  }

  var next = 1;
  for (final id in graph.keys) {
    final n = int.tryParse(id);
    if (n != null && n >= next) next = n + 1;
  }
  String add(String type, Map<String, dynamic> inputs) {
    final id = '${next++}';
    graph[id] = {'class_type': type, 'inputs': inputs};
    return id;
  }

  final loader = add('UpscaleModelLoader', {'model_name': model});
  var pixels = <Object>[load, 0];
  for (var i = 0; i < upscalePasses(upscalerFactor(model), scale); i++) {
    final up = add('ImageUpscaleWithModel', {'upscale_model': [loader, 0], 'image': pixels});
    pixels = [up, 0];
  }
  final sharpen = add('ImageSharpen', {
    'image': pixels,
    'sharpen_radius': serverSharpenRadius.round(),
    'sigma': 1.0,
    'alpha': serverSharpenPercent / 100,
  });
  final fit = add('ImageScale', {
    'image': [sharpen, 0],
    'upscale_method': 'bicubic',
    'width': width,
    'height': height,
    'crop': 'disabled',
  });
  const tiled = {'tile_size': serverVaeTile, 'overlap': 64, 'temporal_size': 64, 'temporal_overlap': 8};
  for (final id in encoders) {
    final f = inputs(graph[id]);
    graph[id] = {
      'class_type': 'VAEEncodeTiled',
      'inputs': {'pixels': [fit, 0], 'vae': f['vae'], ...tiled},
    };
  }
  for (final e in graph.entries.toList()) {
    if (type(e.value) != 'VAEDecode') continue;
    final f = inputs(e.value);
    graph[e.key] = {
      'class_type': 'VAEDecodeTiled',
      'inputs': {'samples': f['samples'], 'vae': f['vae'], ...tiled},
    };
  }
}
