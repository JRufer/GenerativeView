// A hires fix done wholly on the server: the original goes up as it is and
// ComfyUI or InvokeAI upscales, sharpens, fits, encodes in tiles, redraws
// it whole with the picture's own model and LoRAs, and decodes in tiles.

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:generativeview/src/core/backends.dart';
import 'package:generativeview/src/core/detail_pass.dart';
import 'package:generativeview/src/core/models.dart';
import 'package:generativeview/src/core/server_upscale.dart';
import 'package:generativeview/src/ui/upscale_dialog.dart' show ServerUpscalePlan;

Uint8List tinyPng() => Uint8List.fromList(const [
      0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, //
      0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ]);

Future<(HttpServer, String)> serve(FutureOr<void> Function(HttpRequest request) handle) async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  server.listen((request) async {
    try {
      await handle(request);
    } catch (e) {
      request.response.statusCode = 500;
      request.response.write('$e');
    }
    await request.response.close();
  });
  return (server, 'http://127.0.0.1:${server.port}');
}

void json(HttpRequest request, Object body) {
  request.response.headers.contentType = ContentType.json;
  request.response.write(jsonEncode(body));
}

GenInfo picture(String source, List<List<String>> raw) => GenInfo.fromJson({
      'source': source,
      'prompt': 'a red fox',
      'negative': '',
      'seed': '7',
      'params': [
        ['Steps', '16'],
        ['CFG scale', '1'],
      ],
      'raw': raw,
      'width': 512,
      'height': 384,
    });

/// A hires fix of [info] at 4×: the original at its own size, the server
/// to enlarge it.
Remix hires(GenInfo info, {String upscaler = ''}) => Remix(
      info: info,
      prompt: info.prompt,
      negative: info.negative,
      seed: 7,
      randomSeed: false,
      count: 1,
      width: 2048,
      height: 1536,
      init: ImageInput(image: tinyPng(), strength: 0.25, upscale: ServerUpscale(model: upscaler, scale: 4)),
    );

/// As InvokeAI 7 saves a Krea 2 picture's graph.
Map<String, dynamic> krea2Graph() => jsonDecode(jsonEncode({
      'id': 'krea2_graph',
      'nodes': {
        'loader': {'id': 'loader', 'type': 'krea2_model_loader', 'model': {'key': 'k2', 'name': 'museByStableYogi'}},
        'pos': {'id': 'pos', 'type': 'krea2_text_encoder', 'prompt': 'a red fox'},
        'lora': {'id': 'lora', 'type': 'krea2_lora_loader', 'lora': {'key': 'grimm'}, 'weight': 0.8},
        'denoise': {'id': 'denoise', 'type': 'krea2_denoise', 'steps': 16, 'width': 512, 'height': 384, 'seed': 7, 'denoising_start': 0.0, 'denoising_end': 1.0},
        'l2i': {'id': 'l2i', 'type': 'qwen_image_l2i', 'is_intermediate': false},
      },
      'edges': [
        {'source': {'node_id': 'loader', 'field': 'transformer'}, 'destination': {'node_id': 'lora', 'field': 'transformer'}},
        {'source': {'node_id': 'lora', 'field': 'transformer'}, 'destination': {'node_id': 'denoise', 'field': 'transformer'}},
        {'source': {'node_id': 'pos', 'field': 'conditioning'}, 'destination': {'node_id': 'denoise', 'field': 'positive_conditioning'}},
        {'source': {'node_id': 'loader', 'field': 'vae'}, 'destination': {'node_id': 'l2i', 'field': 'vae'}},
        {'source': {'node_id': 'denoise', 'field': 'latents'}, 'destination': {'node_id': 'l2i', 'field': 'latents'}},
      ],
    })) as Map<String, dynamic>;

/// A ComfyUI workflow as a picture carries it.
Map<String, dynamic> comfyWorkflow() => {
      '4': {'class_type': 'CheckpointLoaderSimple', 'inputs': {'ckpt_name': 'krea2.safetensors'}},
      '10': {'class_type': 'LoraLoader', 'inputs': {'lora_name': 'grimm.safetensors', 'strength_model': 0.8, 'model': ['4', 0], 'clip': ['4', 1]}},
      '5': {'class_type': 'EmptyLatentImage', 'inputs': {'width': 512, 'height': 384, 'batch_size': 1}},
      '6': {'class_type': 'CLIPTextEncode', 'inputs': {'text': 'a red fox', 'clip': ['10', 1]}},
      '3': {'class_type': 'KSampler', 'inputs': {'seed': 1, 'steps': 16, 'denoise': 1.0, 'model': ['10', 0], 'positive': ['6', 0], 'latent_image': ['5', 0]}},
      '8': {'class_type': 'VAEDecode', 'inputs': {'samples': ['3', 0], 'vae': ['4', 2]}},
      '9': {'class_type': 'SaveImage', 'inputs': {'images': ['8', 0]}},
    };

bool joins(List<dynamic> edges, String from, String out, String to, String into) => edges.any((e) =>
    e['source']['node_id'] == from && e['source']['field'] == out && e['destination']['node_id'] == to && e['destination']['field'] == into);

void main() {
  test('the best upscale model a server has is picked, or the one asked for', () {
    expect(pickUpscaler(const []), isNull);
    expect(pickUpscaler(const ['RealESRGAN_x2plus', 'RealESRGAN_x4plus', 'SwinIR']), 'RealESRGAN_x4plus');
    expect(pickUpscaler(const ['models/RealESRGAN_x4plus.pth', '4x-UltraSharp.pth']), 'models/RealESRGAN_x4plus.pth');
    expect(pickUpscaler(const ['2xNomos', 'myFavourite_4x']), 'myFavourite_4x', reason: 'any 4× model before a 2× one');
    expect(pickUpscaler(const ['RealESRGAN_x4plus', '4x-UltraSharp'], '4x-UltraSharp.pth'), '4x-UltraSharp');
    expect(pickUpscaler(const ['RealESRGAN_x4plus'], 'gone'), 'RealESRGAN_x4plus', reason: 'one no longer there gives way');
    expect(upscalerFactor('RealESRGAN_x4plus.pth'), 4);
    expect(upscalerFactor('RealESRGAN_x2plus'), 2);
    expect(upscalerFactor('4x-UltraSharp'), 4);
    expect(upscalerFactor('2xNomosUni_span'), 2);
    expect(upscalerFactor('SwinIR'), 4, reason: 'most are 4×');
    expect(upscalePasses(4, 4), 1);
    expect(upscalePasses(4, 5), 2);
    expect(upscalePasses(2, 4), 2);
    expect(upscalePasses(4, 1.5), 1);
  });

  test('InvokeAI: the server upscales, sharpens and fits the picture before encoding it in tiles', () {
    final graph = krea2Graph();
    invokeImageToImage(graph, image: 'up1.png', strength: 0.25);
    invokeServerUpscale(graph, image: 'up1.png', model: {'key': 'esr', 'name': 'RealESRGAN_x4plus'}, scale: 4, width: 2048, height: 1536);
    final nodes = graph['nodes'] as Map<String, dynamic>;
    final edges = graph['edges'] as List;
    final up = nodes['generativeview_upscale'] as Map;
    expect(up['type'], 'spandrel_image_to_image_autoscale');
    expect(up['image'], {'image_name': 'up1.png'}, reason: 'the original, enlarged on the server');
    expect(up['image_to_image_model'], {'key': 'esr', 'name': 'RealESRGAN_x4plus'});
    expect(up['scale'], 4);
    expect(nodes['generativeview_sharpen'], containsPair('type', 'unsharp_mask'));
    expect(nodes['generativeview_sharpen'], containsPair('radius', 2));
    expect(nodes['generativeview_sharpen'], containsPair('strength', 60));
    expect(nodes['generativeview_fit'], containsPair('width', 2048));
    expect(nodes['generativeview_fit'], containsPair('height', 1536));
    expect(joins(edges, 'generativeview_upscale', 'image', 'generativeview_sharpen', 'image'), isTrue);
    expect(joins(edges, 'generativeview_sharpen', 'image', 'generativeview_fit', 'image'), isTrue);
    expect(joins(edges, 'generativeview_fit', 'image', 'generativeview_i2l', 'image'), isTrue);
    final encoder = nodes['generativeview_i2l'] as Map;
    expect(encoder.containsKey('image'), isFalse, reason: 'what is wired in, not the upload');
    expect(encoder['tiled'], isTrue);
    expect(encoder['tile_size'], 1024);
    expect(nodes['l2i']['tiled'], isTrue, reason: 'decoded in tiles too');
    // One pass over all of it, with its own model and LoRA.
    expect(nodes['denoise']['width'], 2048);
    expect(nodes['denoise']['height'], 1536);
    expect(nodes['denoise']['denoising_start'], closeTo(0.75, 1e-9));
    expect(joins(edges, 'lora', 'transformer', 'denoise', 'transformer'), isTrue);
    expect(nodes['loader']['model'], {'key': 'k2', 'name': 'museByStableYogi'});
  });

  test('InvokeAI: a graph that does not encode the picture is said plainly', () {
    final graph = krea2Graph();
    expect(
      () => invokeServerUpscale(graph, image: 'up1.png', model: const {}, scale: 2, width: 1024, height: 768),
      throwsA(isA<BackendException>()),
    );
  });

  test('ComfyUI: the server upscales with its model, sharpens, scales and encodes and decodes in tiles', () {
    final graph = comfyWorkflow();
    comfyImageToImage(graph, image: 'up/in.png', strength: 0.25);
    comfyServerUpscale(graph, image: 'up/in.png', model: 'RealESRGAN_x4plus.pth', scale: 4, width: 2048, height: 1536);
    Map<String, dynamic> only(String type) => graph.values.cast<Map<String, dynamic>>().singleWhere((n) => n['class_type'] == type);
    String idOf(String type) => graph.entries.singleWhere((e) => (e.value as Map)['class_type'] == type).key;
    final load = idOf('LoadImage');
    expect(only('UpscaleModelLoader')['inputs'], {'model_name': 'RealESRGAN_x4plus.pth'});
    final up = only('ImageUpscaleWithModel')['inputs'] as Map;
    expect(up['image'], [load, 0]);
    expect(up['upscale_model'], [idOf('UpscaleModelLoader'), 0]);
    final sharpen = only('ImageSharpen')['inputs'] as Map;
    expect(sharpen['image'], [idOf('ImageUpscaleWithModel'), 0]);
    final fit = only('ImageScale')['inputs'] as Map;
    expect(fit, containsPair('width', 2048));
    expect(fit, containsPair('height', 1536));
    expect(fit['image'], [idOf('ImageSharpen'), 0]);
    final encode = only('VAEEncodeTiled')['inputs'] as Map;
    expect(encode['pixels'], [idOf('ImageScale'), 0]);
    expect(encode['vae'], ['4', 2], reason: 'the VAE it decodes with');
    expect(encode['tile_size'], 1024);
    expect(graph.values.where((n) => (n as Map)['class_type'] == 'VAEEncode'), isEmpty);
    expect(graph['8']['class_type'], 'VAEDecodeTiled');
    expect(graph['8']['inputs']['samples'], ['3', 0]);
    // Its own model and LoRA, redrawing lightly.
    expect(graph['3']['inputs']['model'], ['10', 0]);
    expect(graph['3']['inputs']['denoise'], 0.25);
    expect(graph['3']['inputs']['latent_image'], [idOf('VAEEncodeTiled'), 0]);
  });

  test('ComfyUI: past what one run of the model reaches, it runs again', () {
    final graph = comfyWorkflow();
    comfyImageToImage(graph, image: 'in.png', strength: 0.3);
    comfyServerUpscale(graph, image: 'in.png', model: 'RealESRGAN_x2plus.pth', scale: 3, width: 1536, height: 1152);
    final runs = graph.values.where((n) => (n as Map)['class_type'] == 'ImageUpscaleWithModel').toList();
    expect(runs, hasLength(2));
  });

  test('ComfyUI: a hires fix asks for its upscale models, uploads the original, and queues the chain', () async {
    final queued = <Map<String, dynamic>>[];
    final (server, base) = await serve((request) async {
      final path = request.uri.path;
      if (path == '/object_info/UpscaleModelLoader') {
        json(request, {
          'UpscaleModelLoader': {
            'input': {
              'required': {
                'model_name': [
                  ['4x-UltraSharp.pth', 'RealESRGAN_x4plus.pth'],
                ],
              },
            },
          },
        });
      } else if (path == '/upload/image') {
        final body = latin1.decode(await request.fold<List<int>>([], (a, b) => a..addAll(b)));
        json(request, {'name': RegExp(r'filename="([^"]+)"').firstMatch(body)!.group(1)!, 'subfolder': '', 'type': 'input'});
      } else if (path == '/prompt') {
        queued.add(jsonDecode(await utf8.decoder.bind(request).join()) as Map<String, dynamic>);
        json(request, {'prompt_id': 'p1'});
      } else {
        request.response.statusCode = 404;
      }
    });
    addTearDown(() => server.close(force: true));
    final ticket = await sendRemix('comfyui', base, hires(picture('comfyui', [['prompt', jsonEncode(comfyWorkflow())]])));
    ticket.stop();
    expect(ticket.message, 'Queued 1 picture in ComfyUI, upscaled on the server with RealESRGAN_x4plus.pth and redrawn whole at strength 0.25');
    final sent = queued.single['prompt'] as Map<String, dynamic>;
    final types = sent.values.map((n) => (n as Map)['class_type']).toSet();
    expect(types, containsAll(['UpscaleModelLoader', 'ImageUpscaleWithModel', 'ImageSharpen', 'ImageScale', 'VAEEncodeTiled', 'VAEDecodeTiled']));
    expect(sent['10']['inputs']['lora_name'], 'grimm.safetensors', reason: 'the LoRA it was made with');
    expect(sent['4']['inputs']['ckpt_name'], 'krea2.safetensors', reason: 'the model it was made with');
  });

  test('ComfyUI: with no upscale model it says what to install', () async {
    final (server, base) = await serve((request) async {
      if (request.uri.path == '/object_info/UpscaleModelLoader') {
        json(request, {'UpscaleModelLoader': {'input': {'required': {'model_name': [<String>[]]}}}});
      } else {
        await request.drain<void>();
        json(request, {'name': 'x.png'});
      }
    });
    addTearDown(() => server.close(force: true));
    await expectLater(
      sendRemix('comfyui', base, hires(picture('comfyui', [['prompt', jsonEncode(comfyWorkflow())]]))),
      throwsA(isA<BackendException>().having((e) => '$e', 'message', contains('upscale_models'))),
    );
  });

  test('InvokeAI: a Krea 2 hires fix keeps its own graph and has the server upscale first', () async {
    final batches = <Map<String, dynamic>>[];
    final (server, base) = await serve((request) async {
      final path = request.uri.path;
      if (path == '/api/v2/models/' && request.uri.queryParameters['model_type'] == 'spandrel_image_to_image') {
        json(request, {
          'models': [
            {'key': 'us', 'hash': 'h1', 'name': '4x-UltraSharp', 'base': 'any', 'type': 'spandrel_image_to_image'},
            {'key': 'esr', 'hash': 'h2', 'name': 'RealESRGAN_x4plus', 'base': 'any', 'type': 'spandrel_image_to_image'},
          ],
        });
      } else if (path == '/api/v1/images/upload') {
        await request.drain<void>();
        json(request, {'image_name': 'up1.png'});
      } else if (path == '/api/v1/queue/default/enqueue_batch') {
        batches.add(jsonDecode(await utf8.decoder.bind(request).join()) as Map<String, dynamic>);
        json(request, {'item_ids': [1]});
      } else {
        request.response.statusCode = 404;
      }
    });
    addTearDown(() => server.close(force: true));
    final ticket = await sendRemix('invokeai', base, hires(picture('invokeai', [['invokeai_graph', jsonEncode(krea2Graph())]])));
    ticket.stop();
    expect(ticket.message, 'Queued 1 picture in InvokeAI, upscaled on the server with RealESRGAN_x4plus and redrawn whole at strength 0.25');
    final nodes = ((batches.single['batch'] as Map)['graph'] as Map)['nodes'] as Map<String, dynamic>;
    expect(nodes['generativeview_upscale']['image_to_image_model']['key'], 'esr');
    expect(nodes['generativeview_upscale']['image'], {'image_name': 'up1.png'});
    expect(nodes['denoise']['width'], 2048);
    expect(nodes['lora']['lora'], {'key': 'grimm'}, reason: 'the LoRA it was made with');
    expect(nodes['loader']['model']['key'], 'k2', reason: 'the model it was made with');
  });

  test('a plan done on the server is kept as such in the render queue', () {
    const plan = ServerUpscalePlan(
      items: [],
      server: 'invokeai',
      refine: true,
      scale: 4,
      strength: 0.25,
      tiles: TileMode.whole,
      onServer: true,
      upscaler: '4x-UltraSharp',
    );
    final back = ServerUpscalePlan.fromJson(jsonDecode(jsonEncode(plan.toJson())) as Map<String, dynamic>);
    expect(back.onServer, isTrue);
    expect(back.upscaler, '4x-UltraSharp');
    expect(back.model, isNull);
    // One queued before this existed is upscaled here, as it was then.
    final old = ServerUpscalePlan.fromJson({'server': 'invokeai', 'refine': true, 'model': 'general', 'scale': 2});
    expect(old.onServer, isFalse);
    expect(old.model, 'general');
  });
}
