package com.jrufer.generativeview

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.app.NotificationManager
import android.app.WallpaperManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.view.Surface
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Rect
import android.media.MediaMetadataRetriever
import android.media.MediaScannerConnection
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.Executors

class MainActivity : FlutterActivity() {
    // The Rust core decodes images itself but has no video decoder on
    // Android, so it asks for a frame here when it needs a video thumbnail.
    private val workers = Executors.newFixedThreadPool(2)
    private var channel: MethodChannel? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Opened by sharing pictures to the app (not on a restart, which
        // would bring the same share in again).
        if (savedInstanceState == null) receiveShared(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == RemixService.ACTION_OPEN_REMIXES) {
            // A "remix done" notification, tapped while the app was open.
            intent.action = Intent.ACTION_MAIN
            channel?.invokeMethod("openRemixes", null)
            return
        }
        receiveShared(intent)
    }

    // --- Remixes -------------------------------------------------------------

    private var askedForNotifications = false
    private var nextDoneId = 4200

    /**
     * [count] remixes are being waited for: while any are, the waiting
     * service runs (see [RemixService]); at none it stops.
     */
    private fun remixWaiting(count: Int) {
        if (count <= 0) {
            stopService(Intent(this, RemixService::class.java))
            return
        }
        askForNotifications()
        if (RemixService.running) {
            // Already in the foreground: only the count changes.
            RemixService.ensureChannels(this)
            notifications().notify(RemixService.ID_WAITING, RemixService.waiting(this, count))
            return
        }
        val intent = Intent(this, RemixService::class.java).putExtra(RemixService.EXTRA_COUNT, count)
        try {
            if (Build.VERSION.SDK_INT >= 26) startForegroundService(intent) else startService(intent)
        } catch (e: Exception) {
            // Not allowed from the background: the app waits while it can,
            // and picks up the rest when next opened.
        }
    }

    /** A remix is back: say so, and open the Remixes collection when tapped. */
    private fun remixDone(title: String, text: String) {
        if (!mayNotify()) return
        RemixService.ensureChannels(this)
        val notification = RemixService.builder(this, RemixService.CHANNEL_DONE)
            .setSmallIcon(R.drawable.ic_stat_remix)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(RemixService.openApp(this, true))
            .setAutoCancel(true)
            .build()
        notifications().notify(nextDoneId++, notification)
    }

    private fun notifications() = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun mayNotify(): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    /** Android 13 and later ask once, the first time a remix is sent. */
    private fun askForNotifications() {
        if (askedForNotifications || mayNotify()) return
        askedForNotifications = true
        if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 41)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val media = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "generativeview/media")
        channel = media
        media
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "videoFrame" -> videoFrame(call, result)
                    "copyFile" -> result.success(copyFiles(listOfNotNull(call.argument<String>("path"))))
                    "copyFiles" -> result.success(copyFiles(call.argument<List<String>>("paths") ?: emptyList()))
                    "shareFiles" -> result.success(shareFiles(call.argument<List<String>>("paths") ?: emptyList()))
                    "trashFiles" -> trashFiles(call.argument<List<String>>("paths") ?: emptyList(), result)
                    "takeShared" -> result.success(takeShared())
                    "readCopiedFile" -> readCopiedFile(result)
                    "openUrl" -> result.success(openUrl(call.argument<String>("url")))
                    "supportedAbis" -> result.success(Build.SUPPORTED_ABIS.toList())
                    "lastExits" -> result.success(lastExits())
                    "installApk" -> installApk(call.argument<String>("path"), call.argument<String>("sha256") ?: "", result)
                    "trashFile" -> trashFile(call.argument<String>("path"), result)
                    "pasteSource" -> pasteSource(result)
                    "wallpaperScreens" -> result.success(wallpaperScreens())
                    "setWallpaper" -> setWallpaper(call, result)
                    "scanFiles" -> {
                        scanFiles(call.argument<List<String>>("paths") ?: emptyList())
                        result.success(null)
                    }
                    "remixWaiting" -> {
                        remixWaiting(call.argument<Int>("count") ?: 0)
                        result.success(null)
                    }
                    "remixDone" -> {
                        remixDone(call.argument<String>("title") ?: "Remix done", call.argument<String>("text") ?: "")
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
    }

    // A Samsung foldable has a separate wallpaper on each screen. Flips are
    // left out: their cover screen has not been tried.
    private fun hasCoverScreen(): Boolean {
        if (!Build.MANUFACTURER.equals("samsung", ignoreCase = true)) return false
        if (Build.MODEL.startsWith("SM-F7")) return false
        return Build.MODEL.startsWith("SM-F9") ||
            packageManager.hasSystemFeature("android.hardware.sensor.hinge_angle")
    }

    private fun displaySize(): Pair<Int, Int> {
        if (Build.VERSION.SDK_INT >= 30) {
            val bounds = windowManager.maximumWindowMetrics.bounds
            return bounds.width() to bounds.height()
        }
        val metrics = resources.displayMetrics
        return metrics.widthPixels to metrics.heightPixels
    }

    // The screens' sizes, the way each panel sits when it is not turned (the
    // Fold 8's main screen is wider than tall). Only the lit one can be
    // measured, so each is remembered when seen, with the Fold 8's until then.
    private fun wallpaperScreens(): Map<String, Any> {
        val (seenWidth, seenHeight) = displaySize()
        if (!hasCoverScreen()) return mapOf("current" to "screen", "width" to seenWidth, "height" to seenHeight)
        val rotation = if (Build.VERSION.SDK_INT >= 30) display?.rotation ?: Surface.ROTATION_0 else Surface.ROTATION_0
        val turned = rotation == Surface.ROTATION_90 || rotation == Surface.ROTATION_270
        val width = if (turned) seenHeight else seenWidth
        val height = if (turned) seenWidth else seenHeight
        val isCover = minOf(width, height).toDouble() / maxOf(width, height) < 0.70
        val saved = getSharedPreferences("wallpaper", Context.MODE_PRIVATE)
        saved.edit()
            .putInt(if (isCover) "coverPanelWidth" else "mainPanelWidth", width)
            .putInt(if (isCover) "coverPanelHeight" else "mainPanelHeight", height)
            .apply()
        return mapOf(
            "current" to if (isCover) "cover" else "main",
            "mainWidth" to saved.getInt("mainPanelWidth", 2448),
            "mainHeight" to saved.getInt("mainPanelHeight", 1848),
            "coverWidth" to saved.getInt("coverPanelWidth", 1248),
            "coverHeight" to saved.getInt("coverPanelHeight", 1972),
        )
    }

    /**
     * What this device is and how the app's last few runs ended, as Android
     * recorded it: the reason (a crash in native code, killed for memory,
     * and so on) and, for a native crash, the readable text of its crash
     * report (the abort message and which library it died in). For telling
     * why a model on the graphics card took the app down.
     */
    private fun lastExits(): Map<String, Any?> {
        val out = HashMap<String, Any?>()
        out["device"] = "${Build.MANUFACTURER} ${Build.MODEL}"
        out["android"] = Build.VERSION.RELEASE
        if (Build.VERSION.SDK_INT >= 31) out["soc"] = "${Build.SOC_MANUFACTURER} ${Build.SOC_MODEL}"
        val exits = ArrayList<Map<String, Any?>>()
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                val manager = getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
                for (e in manager.getHistoricalProcessExitReasons(null, 0, 4)) {
                    val m = HashMap<String, Any?>()
                    m["reason"] = e.reason
                    m["status"] = e.status
                    m["description"] = e.description
                    m["time"] = e.timestamp
                    m["rss"] = e.rss
                    if (e.reason == ApplicationExitInfo.REASON_CRASH_NATIVE) {
                        m["trace"] = try {
                            e.traceInputStream?.use { readableText(it.readBytes()) }
                        } catch (_: Exception) {
                            null
                        }
                    }
                    exits.add(m)
                }
            } catch (_: Exception) {
            }
        }
        out["exits"] = exits
        return out
    }

    /** The runs of readable text in [bytes] (a crash report is a binary record), the first few thousand characters. */
    private fun readableText(bytes: ByteArray): String {
        val out = StringBuilder()
        val run = StringBuilder()
        for (b in bytes) {
            val c = b.toInt()
            if (c in 32..126) {
                run.append(c.toChar())
            } else {
                if (run.length >= 6) out.append(run).append('\n')
                run.setLength(0)
                if (out.length > 6000) break
            }
        }
        if (run.length >= 6 && out.length <= 6000) out.append(run)
        return out.toString()
    }

    private fun setWallpaper(call: MethodCall, result: MethodChannel.Result) {
        val path = call.argument<String>("path")
        val writes = call.argument<List<Map<String, Any>>>("writes") ?: emptyList()
        workers.execute {
            val done = try {
                writeWallpapers(path, writes)
            } catch (e: Exception) {
                emptyList<Boolean>()
            } catch (e: OutOfMemoryError) {
                emptyList<Boolean>()
            }
            runOnUiThread { result.success(done) }
        }
    }

    private fun writeWallpapers(path: String?, writes: List<Map<String, Any>>): List<Boolean> {
        if (path == null) return emptyList()
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        var sample = 1
        while (maxOf(bounds.outWidth, bounds.outHeight) / sample > 8192) sample *= 2
        val options = BitmapFactory.Options().apply { inSampleSize = sample }
        val bitmap = BitmapFactory.decodeFile(path, options) ?: return emptyList()
        val manager = WallpaperManager.getInstance(applicationContext)
        val done = writes.map { write ->
            val crop = Rect(
                ((write["left"] as Number).toInt() / sample).coerceIn(0, bitmap.width),
                ((write["top"] as Number).toInt() / sample).coerceIn(0, bitmap.height),
                ((write["right"] as Number).toInt() / sample).coerceIn(0, bitmap.width),
                ((write["bottom"] as Number).toInt() / sample).coerceIn(0, bitmap.height),
            )
            val which = (write["which"] as Number).toInt()
            var id = setBitmap(manager, bitmap, crop, which)
            // The screen bits are undocumented. If they are ever refused, a
            // plain call still reaches the screen that is lit.
            if (id == 0 && which > 3 && write["active"] == true) {
                id = setBitmap(manager, bitmap, crop, which and 3)
            }
            id != 0
        }
        bitmap.recycle()
        return done
    }

    // One UI's screen bits are outside the values lint knows.
    @SuppressLint("WrongConstant")
    private fun setBitmap(manager: WallpaperManager, bitmap: Bitmap, crop: Rect, which: Int): Int =
        try {
            manager.setBitmap(bitmap, crop, false, which)
        } catch (e: Exception) {
            0
        }

    // Files moved by the app: tell the media store, so gallery apps drop
    // the old place and find the new one (a path that is gone is removed).
    private fun scanFiles(paths: List<String>) {
        if (paths.isEmpty()) return
        MediaScannerConnection.scanFile(applicationContext, paths.toTypedArray(), null, null)
    }

    private fun videoFrame(call: MethodCall, result: MethodChannel.Result) {
        val path = call.argument<String>("path")
        if (path == null) {
            result.error("args", "path is required", null)
            return
        }
        workers.execute {
            val jpeg = try {
                firstFrameJpeg(path)
            } catch (e: Exception) {
                null
            }
            runOnUiThread {
                if (jpeg != null) {
                    result.success(jpeg)
                } else {
                    result.error("decode", "could not read a frame from $path", null)
                }
            }
        }
    }

    private fun firstFrameJpeg(path: String): ByteArray? {
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(path)
            val frame: Bitmap = retriever.getFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
                ?: return null
            val out = ByteArrayOutputStream()
            frame.compress(Bitmap.CompressFormat.JPEG, 90, out)
            frame.recycle()
            return out.toByteArray()
        } finally {
            retriever.release()
        }
    }

    // "Copy image": the clipboard gets an address for the file itself (see
    // CopiedFileProvider), not a re-encoded picture, so whatever it is pasted
    // into receives the original bytes, generation data included.
    /** Open a web page in the user's browser. */
    // --- Updates -------------------------------------------------------------

    /**
     * Hand a downloaded update to the system installer, which asks before it
     * updates. Answers "started", "permission" (the user must first let the
     * app install apps; their settings page is opened), "mismatch" (the file
     * is not the one GitHub lists) or "failed".
     */
    private fun installApk(path: String?, sha256: String, result: MethodChannel.Result) {
        val file = path?.let { UpdateFileProvider.fileFor(this, it) }
        if (file == null) {
            result.success("failed")
            return
        }
        workers.execute {
            val matches = sha256.isEmpty() || UpdateFileProvider.sha256(file) == sha256.lowercase()
            runOnUiThread {
                if (!matches) {
                    result.success("mismatch")
                    return@runOnUiThread
                }
                if (Build.VERSION.SDK_INT >= 26 && !packageManager.canRequestPackageInstalls()) {
                    try {
                        startActivity(
                            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName"))
                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                    } catch (e: Exception) {
                    }
                    result.success("permission")
                    return@runOnUiThread
                }
                try {
                    val intent = Intent(Intent.ACTION_VIEW)
                        .setDataAndType(UpdateFileProvider.uriFor(this, file), UpdateFileProvider.APK_TYPE)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                    startActivity(intent)
                    result.success("started")
                } catch (e: Exception) {
                    result.success("failed")
                }
            }
        }
    }

    private fun openUrl(url: String?): Boolean {
        if (url == null || !(url.startsWith("https://") || url.startsWith("http://"))) return false
        return try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (e: Exception) {
            false
        }
    }

    /** The media files among [paths] that can be handed to another app. */
    private fun shareable(paths: List<String>): List<File> =
        paths.map { File(it) }.filter { it.isFile && CopiedFileProvider.typeOf(it) != null }

    private fun copyFiles(paths: List<String>): Boolean {
        val files = shareable(paths)
        if (files.isEmpty()) return false
        return try {
            val clip = ClipData.newUri(contentResolver, files.first().name, CopiedFileProvider.uriFor(this, files.first()))
            for (file in files.drop(1)) clip.addItem(ClipData.Item(CopiedFileProvider.uriFor(this, file)))
            val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            clipboard.setPrimaryClip(clip)
            true
        } catch (e: Exception) {
            false
        }
    }

    // --- Sharing -------------------------------------------------------------

    /**
     * Offer [paths] to another app through the system's share sheet, as the
     * files themselves (so the generation data goes too). The app chosen may
     * read those files, and only those.
     */
    private fun shareFiles(paths: List<String>): Boolean {
        val files = shareable(paths)
        if (files.isEmpty()) return false
        val uris = ArrayList(files.map { CopiedFileProvider.uriFor(this, it) })
        val types = files.mapNotNull { CopiedFileProvider.typeOf(it) }.toSet()
        val type = when {
            types.size == 1 -> types.first()
            types.all { it.startsWith("image/") } -> "image/*"
            types.all { it.startsWith("video/") } -> "video/*"
            else -> "*/*"
        }
        val send = if (uris.size == 1) {
            Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris.first())
        } else {
            Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        send.type = type
        // The grant travels with the clip data.
        val clip = ClipData.newUri(contentResolver, files.first().name, uris.first())
        for (uri in uris.drop(1)) clip.addItem(ClipData.Item(uri))
        send.clipData = clip
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return try {
            val title = if (files.size == 1) files.first().name else "${files.size} files"
            startActivity(Intent.createChooser(send, "Share $title").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            true
        } catch (e: Exception) {
            false
        }
    }

    /** Paths of pictures shared to the app, waiting for the app to take them. */
    private val shared = mutableListOf<String>()

    private fun takeShared(): List<String> {
        val out = shared.toList()
        shared.clear()
        return out
    }

    /** Where pictures shared to the app are kept: a folder of their own. */
    private fun sharedDir(): File {
        val pictures = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES), "GenerativeView/Shared")
        if ((pictures.isDirectory || pictures.mkdirs()) && pictures.canWrite()) return pictures
        // Without access to shared storage yet: the app's own folder.
        return File(getExternalFilesDir(null) ?: filesDir, "Shared").apply { mkdirs() }
    }

    /**
     * Pictures shared to the app from another (a browser, a chat): copied,
     * byte for byte, into the shared folder, so they can be browsed, searched
     * and remixed like any other. The app is told once they are there.
     */
    private fun receiveShared(intent: Intent?) {
        if (intent == null) return
        val uris = mutableListOf<Uri>()
        @Suppress("DEPRECATION")
        when (intent.action) {
            Intent.ACTION_SEND -> (intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))?.let { uris.add(it) }
            Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let { uris.addAll(it) }
            else -> return
        }
        if (uris.isEmpty()) {
            intent.clipData?.let { clip -> for (i in 0 until clip.itemCount) clip.getItemAt(i).uri?.let { uris.add(it) } }
        }
        // Handled: a later restart must not bring it in again.
        intent.action = Intent.ACTION_MAIN
        if (uris.isEmpty()) return
        workers.execute {
            val dir = sharedDir()
            val saved = uris.mapNotNull { uri -> saveShared(uri, dir) }
            runOnUiThread {
                if (saved.isEmpty()) return@runOnUiThread
                shared.addAll(saved)
                channel?.invokeMethod("sharedReady", null)
            }
        }
    }

    private fun saveShared(uri: Uri, dir: File): String? = try {
        val type = contentResolver.getType(uri) ?: ""
        var name: String? = null
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) name = c.getString(0)
        }
        val extension = when {
            type == "image/png" -> "png"
            type == "image/jpeg" -> "jpg"
            type == "image/webp" -> "webp"
            type == "image/gif" -> "gif"
            type.startsWith("video/") -> type.removePrefix("video/").let { if (it == "quicktime") "mov" else it }
            else -> "png"
        }
        val base = (name ?: "shared").substringBeforeLast('.').replace(Regex("[\\/:*?\"<>|]"), "_").ifBlank { "shared" }
        val given = (name ?: "").substringAfterLast('.', "").lowercase()
        val ext = if (given.isNotEmpty() && CopiedFileProvider.typeOf(File("x.$given")) != null) given else extension
        var target = File(dir, "$base.$ext")
        var n = 1
        while (target.exists()) {
            target = File(dir, "${base}_${n++}.$ext")
        }
        contentResolver.openInputStream(uri)?.use { input -> target.outputStream().use { input.copyTo(it) } }
        if (target.isFile && target.length() > 0) target.absolutePath else null
    } catch (e: Exception) {
        null
    }

    // What an app pasting the clipboard would read. Used by the integration
    // test to check that a copied image arrives unchanged.
    private fun readCopiedFile(result: MethodChannel.Result) {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val uri = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
        if (uri == null) {
            result.success(null)
            return
        }
        workers.execute {
            val bytes = try {
                contentResolver.openInputStream(uri)?.use { it.readBytes() }
            } catch (e: Exception) {
                null
            }
            runOnUiThread { result.success(bytes) }
        }
    }

    // --- Deleting and pasting ----------------------------------------------

    private var trashResult: MethodChannel.Result? = null

    /**
     * Move a file to the system trash (Android 11+), through MediaStore, which
     * asks the user itself. Answers "trashed", "cancelled", or "unsupported"
     * when the file can't be trashed (older Android, or a file MediaStore
     * doesn't know), so the caller can offer to delete it outright.
     */
    private fun trashFile(path: String?, result: MethodChannel.Result) =
        trashFiles(listOfNotNull(path), result)

    /**
     * Move several files to the trash with one prompt. "unsupported" when any
     * of them can't be trashed this way, so none is touched and the caller
     * deals with them one by one.
     */
    private fun trashFiles(paths: List<String>, result: MethodChannel.Result) {
        if (paths.isEmpty() || Build.VERSION.SDK_INT < Build.VERSION_CODES.R || trashResult != null) {
            result.success("unsupported")
            return
        }
        workers.execute {
            val uris = try {
                paths.map { mediaUriFor(it) }
            } catch (e: Exception) {
                listOf(null)
            }
            runOnUiThread {
                if (uris.any { it == null } || Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
                    result.success("unsupported")
                    return@runOnUiThread
                }
                try {
                    val request = MediaStore.createTrashRequest(contentResolver, uris.filterNotNull(), true)
                    trashResult = result
                    startIntentSenderForResult(request.intentSender, TRASH_REQUEST, null, 0, 0, 0)
                } catch (e: Exception) {
                    trashResult = null
                    result.success("unsupported")
                }
            }
        }
    }

    /** The MediaStore address of the file at [path], if it has one. */
    private fun mediaUriFor(path: String): Uri? {
        val files = MediaStore.Files.getContentUri("external")
        contentResolver.query(
            files,
            arrayOf(MediaStore.Files.FileColumns._ID),
            "${MediaStore.Files.FileColumns.DATA} = ?",
            arrayOf(path),
            null,
        )?.use { cursor ->
            if (cursor.moveToFirst()) return ContentUris.withAppendedId(files, cursor.getLong(0))
        }
        return null
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == TRASH_REQUEST) {
            val result = trashResult
            trashResult = null
            result?.success(if (resultCode == Activity.RESULT_OK) "trashed" else "cancelled")
            return
        }
        super.onActivityResult(requestCode, resultCode, data)
    }

    /**
     * What a paste would bring in: {"path"} for a file of ours copied with
     * Copy image, otherwise {"bytes", "type", "name"} read through the
     * clipboard's address; null when it holds no picture or video.
     */
    private fun pasteSource(result: MethodChannel.Result) {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val clip = clipboard.primaryClip
        // Every item on the clip, not just the first: copying several images
        // puts one address per image there.
        val uris = if (clip == null) emptyList() else (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
        if (uris.isEmpty()) {
            result.success(null)
            return
        }
        workers.execute {
            val found = uris.mapNotNull { pasteItem(it) }
            // The first item as before, the rest under "more".
            val answer: Map<String, Any>? = found.firstOrNull()?.let { first ->
                if (found.size == 1) first else first + ("more" to found.drop(1))
            }
            runOnUiThread { result.success(answer) }
        }
    }

    /** One clipboard item to paste: {"path"} for a file of ours, else its bytes. */
    private fun pasteItem(uri: Uri): Map<String, Any>? {
        if (uri.authority == packageName + ".copied") {
            val path = uri.path
            if (path != null && File(path).isFile) return mapOf("path" to path)
        }
        return try {
            val type = contentResolver.getType(uri)
            if (type == null || !(type.startsWith("image/") || type.startsWith("video/"))) {
                null
            } else {
                var name: String? = null
                contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                    if (c.moveToFirst()) name = c.getString(0)
                }
                val bytes = contentResolver.openInputStream(uri)?.use { it.readBytes() }
                if (bytes == null) null else buildMap {
                    put("bytes", bytes)
                    put("type", type)
                    name?.let { put("name", it) }
                }
            }
        } catch (e: Exception) {
            null
        }
    }

    companion object {
        private const val TRASH_REQUEST = 4101
    }

    override fun onDestroy() {
        workers.shutdown()
        super.onDestroy()
    }
}
