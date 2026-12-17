# GenerativeView

A fast image browser for folders of AI-generated images, for Linux, Windows, macOS and Android.

Point it at an output folder and it shows a resizable grid of everything in it, reads the generation metadata out of each file (ComfyUI, InvokeAI, A1111/Forge), and lets you search the folder by prompt, model, LoRA, seed or file name. Tap any value to copy it; press and hold one to see every image that shares it.

![The grid with search results and the metadata panel](docs/screenshot-metadata.png)

## What it does

- **Grid** of images and videos from a folder and, optionally, its sub-folders. Resize tiles with the slider, pinch, `Ctrl` + scroll or `Ctrl` `+`/`-`. The crop button (or `C`) switches tiles between cropped-to-fill and showing the whole image.
- **Focus view**: double tap (or `Enter` / `Space`) opens one image; swipe or use the arrow keys to move through the folder; pinch or turn the scroll wheel to zoom; double tap (or `Enter` / `Space` / `Esc`) to go back.
- **Zoom** is measured against the image's real size and moves in steps of 10 %: each notch of the wheel goes to the next multiple of ten, and a pinch settles on the nearest one when you let go. A chip shows the percentage while you zoom; it turns blue, and stays, at exactly 100 % (one image pixel per screen pixel). The size at which the image just fits the window is a stop too. You can zoom out as far as that, or as far as 100 % when fitting the window means enlarging the image. You can zoom in as far as 400 %, or as far as the fitted size when that is larger still.
- **Metadata panel** on the right for the selected image: prompt, negative prompt, seed, model, LoRAs with weights, other models (VAE, text encoders, ControlNet, upscalers), sampler settings, the full ComfyUI node graph, and the raw JSON exactly as stored. Tap a value to copy it. "Copy as tags" gives `<lora:name:weight>`; "Copy all" gives every field as text.
- **Photos and other pictures**: a picture with no generation data shows what a photo editor would instead. Shutter, aperture, ISO and focal length are side by side at the top, then the camera and lens, the rest of the exposure settings, when it was taken, its title, caption, keywords and copyright, where it was taken, and the file itself (size in megapixels, color, bit depth, color profile, resolution). **All tags** opens every EXIF, IPTC and XMP tag in the file. Tap any value to copy it.
- **Filter by what an image used**: right-click, or press and hold, the seed, a model, a LoRA or a sampler setting in the metadata panel and choose "Show only images…". On the **LoRAs** heading that means every image that uses all of the LoRAs listed, at any strength; on a single LoRA, every image that uses that one. The filter appears in the search box as ordinary search text, so it can be edited, cleared or pinned.
- **Search** across the folder as you type. It finds whole words in prompts (`fox` is not `foxglove`), and names of files, models and LoRAs that start with what you typed. The best matches come first: see [Search syntax](#search-syntax).
- **Content search**: the switch at the left end of the search box goes from searching the metadata (the magnifying glass) to describing what you are looking for (the magnifying glass over a picture): `a fox in the snow` then finds pictures that *show* that, whatever their prompts say. Only pictures that match are listed, the best match first. It needs a model (DataComp CLIP ViT-B/32, 605 MB), which the app offers to download the first time and then runs on your device; see [Content search](#content-search) below. Click the switch again to go back.
- **Room to type**: while you are typing in it the search box grows over the folder's name and shrinks back when you are done; the count of matches stays in view beside it. Where the window is too narrow for everything on one line (a phone, a tablet held upright, a narrow window), the bar becomes two rows: the folder's name and the tools on top, and the search box and the tile size slider underneath, each with room of its own. That, the search switch and the two panels move into place over a fifth of a second, or at once where the system is set to reduce motion.
- **Pinned searches**: type a search and click the pin beside the ✕ to keep it. Clicking in the search box lists your pinned searches underneath; click one to run it, or its ✕ to remove it. Typing narrows the list to the pins that contain what you typed.
- **Usage** (the bar-chart button; in a narrow window it is in the sort menu): which models, LoRAs, samplers, schedulers, step counts, CFG values, sizes and prompt words the folder's images use most, how each one's use is spread over time, and a timeline of images per day, week, month or year. Click anything to go back to the grid showing only the images behind that number.
- **Ratings, flags and collections**: give a picture one to five stars (keys `1`–`5`, or the stars in the metadata panel), flag it to keep (`P`) or reject (`X`), and put it in any number of collections (`B`). Stars and flags show on the tiles; rejected pictures fade back. They are saved in a small `.generativeview.json` file in each picture's own folder, not inside the app, so a folder synced between machines carries them along: rate on the tablet, see the stars on the desktop. Edits made elsewhere show up as soon as the file changes. Collections are listed in the folder panel; tap one to see its pictures. See [Notes files](#notes-files).
- **Filters** (the sliders button, or `F`): every model, LoRA, collection, prompt, prompt word, sampler, scheduler, step count, CFG, size and tool the folder's pictures used, with how many each, as chips to tap; plus a minimum star rating and keep / reject. Chips in one group widen the selection (this model or that one), groups narrow it (this model and that sampler). The filters are written into the search box as ordinary search text, so a typed search and filters work together, and the whole thing can be pinned. The button shows how many filters are on.
- **Filters over the grid**: while any filter is on, a bar over the grid lists each one as a chip with a cross to take it off, **Clear all**, how many pictures are showing, and **Save as smart collection**.
- **Smart collections**: filters or a search kept under a name, from the bar over the grid, the filter panel, or the **+** beside *Smart collections* in the folder panel. Each is a few rules that must all match (model is…, LoRA contains…, rating at least…, prompt word…, flag, sampler, steps, CFG, size, date, or any search text), with a live count and a strip of the pictures they match as you edit them. They are listed in the folder panel with how many pictures each matches now, which keeps up as pictures arrive, are rated or are deleted. Tap one to show it (and again to go back); right-click or press and hold it to edit or delete it. While one is showing, the bar over the grid names it, with **Edit**. They are saved in the `.generativeview.json` notes file of the folder they were made in (see [Notes files](#notes-files)), so they sync with the folder like ratings do, and they apply to that folder and every folder below it.
- **Comes back where you left off**: on a fresh start the app reopens the folder, the search, filters, collection or smart collection that was showing. A folder given on the command line opens on its own, with no search.
- **Filter by prompt** like any other value: right-click or press and hold the prompt (or the negative prompt) in the metadata panel and choose "Show only images with this prompt".
- **Prompt check** (under the prompt in the metadata panel, once content search's model is installed): which phrases of the prompt the model actually sees in the picture, each as a chip: a tick for one it sees, a crossed eye for one it does not. Above them it says, for example, *Seen in the picture: 5 of 7 phrases*. The prompt is cut at commas, full stops and `BREAK`, with weights, brackets and `<lora:…>` tags taken off; phrases that only ask for quality (`masterpiece`, `best quality`, `8k`, `score_9`) are shown greyed and not looked for, since no picture shows them. Each phrase is measured the way a content search is, against the picture's own run of everyday words, so "seen" means the same as a content search matching it. For a picture content search has looked at it shows at once; for one it has not, **Check the prompt against the picture** looks there and then. It is the model's judgement: good at what a picture is of, weak at small details, counting and text, so a phrase not seen may still be there.
- **More like this** (`L`, or from the image menu or the metadata panel): the pictures that look like the selected one, most alike first, using the content-search model. It can be combined with any other search, `rating:4+ similar:"…"`.
- **Remix** (`R`): the picture's prompt and negative prompt in an editor, with its seed (or a random one each time), size and a count, and a button that queues them on **ComfyUI**, **InvokeAI** or **Forge / A1111**. ComfyUI and InvokeAI get the picture's own workflow with those values changed in place when it carries one; a picture from another program gets a standard text-to-image workflow built from its settings instead (the same model and LoRAs, matched by name against what that server has installed, with its prompt, seed, steps, CFG, sampler and size; InvokeAI builds for SD 1.x, SD 2.x, SDXL and Krea 2: a single-file Krea 2 model gets the Qwen-Image VAE and Qwen3-VL 4B encoder installed beside it on the server, the ones the picture names when it names them. When the server has no model of the name the picture saved, as when ComfyUI saved `krea2_turbo_fp8_scaled.safetensors` and InvokeAI has `Krea-2-Turbo`, a Krea 2 picture gets the server's closest Krea 2 model instead, Turbo for a Turbo picture, and the message on sending says which). Forge gets the settings as values. So any picture with generation data can go to any of the three. Width and height are locked to the picture's shape by default (the blue lock above the swap button): a new width brings the height along, and the side that changed glows for a moment; unlock it (white) to set each freely. A folded **Steps & CFG** section has a slider and a box to type into for each, starting at the picture's values (the heading shows them, blue once changed), with a button back to the picture's own; the new values replace the picture's in its workflow, wherever its own steps and CFG are, so a second pass with settings of its own keeps them. A folded **LoRAs** section lists each LoRA the picture was made with, with a switch to leave it out and a slider from −1 to 2 that starts at the picture's weight and shows in grey how far it has been moved. **Check trigger words** there looks each LoRA up on Civitai (by its name and hash, only when pressed) and lists the words that trigger it under it: those already in the prompt ticked, the others a tap away from being added to the start of the prompt. A LoRA left on with none of its trigger words in the prompt is outlined, and the heading says so even while the section is folded. What was found is remembered while the app is open. The remix is made with those settings: ComfyUI and InvokeAI workflows have the LoRA nodes of those turned off taken out and the rest reweighted, and `<lora:…>` tags in the prompt follow suit (Forge is given tags for LoRAs it would otherwise not load). Server addresses are set once, under ⋮ › Generation servers, each with a Test button. Nothing is sent until Send is pressed. While a remix (or an upscale) is under way, a small round blue button in the bottom right corner of the grid (in the top bar in the focus view) spins, with a count on it of the renders still to come (a remix of 4 shows 4, then 3 as each picture comes back; done ones are not counted); tap it for a card saying what is running (**Remix Running**, **2 Remixes Running**, each upscale with its progress and a way to stop it). When everything is back the button turns to a tick: tap it to go to the new pictures, picked out by a short animation (remixes in the **Remixes** collection, upscales and hires fixes in the **Upscales** collection), or press and hold (right-click) it to put it away. With remixes and upscales both done, it opens the card instead, with a **Remix Done** and an **Upscale Done** row to choose between. Every remix is saved beside its original as `name_remix1.png` and put in the **Remixes** collection, which is made the first time. Closing the app, or the system stopping it, does not lose a ComfyUI or InvokeAI remix: what is still out is remembered, and the next time the app starts it waits for those again and saves them as usual (for up to a week; a remix the server no longer has, because it was restarted or its queue cleared, is given up on and said so). Forge hands its pictures back only over the request that asked for them, so a Forge remix needs the app open until it is back; Forge saves it in its own outputs folder either way. On **Android**, while any remix is out a quiet notification says so and keeps the app waiting with the screen locked, and each remix that comes back while the app is not on screen brings a **Remix done** notification; tap it to see the new pictures in the Remixes collection (Android 13 and later ask once whether the app may notify).
- **Image to image** (in Remix, when you pick it over *Text to image*): the picture itself is sent as the starting point, with a **denoising strength** slider from 0 (keep it) to 1 (redraw it almost from scratch). **Paint a mask…** opens the picture full size to paint over, with a **Brush** or by **Trace**-ing round a shape (filled when you let go), **Paint** or **Erase**, undo, invert and clear; pinch or the wheel zooms, two fingers or the right mouse button move. Only the painted part is redrawn and the rest kept; with nothing painted, all of it is. ComfyUI gets its own workflow with the empty latent swapped for the uploaded picture (encoded with the VAE the workflow decodes with, its sampler's denoise set to the strength, and with a mask, a latent noise mask); a picture from elsewhere gets a built text-to-image workflow changed the same way. InvokeAI gets the picture's own graph, as InvokeAI saved it, started from the picture the way InvokeAI's canvas does it: the image-to-latents node that matches the graph's decoder (`qwen_image_i2l` for Krea 2, `flux_vae_encode` for FLUX, `i2l` for SD…) fed to its denoise step, which starts part way along, and with a mask, a denoise mask; so it works for whatever model the picture was made with, Krea 2 included (checked against InvokeAI 7.0 alpha). A picture from another program gets a built graph that starts from it instead (SD 1.x, SD 2.x, SDXL and Krea 2). Forge and A1111 get their img2img endpoint, with the mask for inpainting. If the width and height no longer match the picture's shape, the middle of it is used.
- **Compare** (`V`, the compare button on the bar over the grid, or the menu, with two to four pictures ticked): the pictures side by side, sized as large as they can be. Pinch, scroll or drag any of them and they all zoom and move together, so the same spot of each is in view; a double tap zooms in there or back out. Their settings are listed beside them in a wide window and under them otherwise, a line per picture (A to D), the settings that differ marked in blue; **Only differences** (`D`) hides the rest. Each prompt is worded against A's: words it adds in blue, words it lacks struck through. Tap a value to copy it.
- **Your taste** (learned from your own stars and flags): once you have rated or flagged at least five pictures you like (four or five stars, or keep) and five you don't (one or two stars, or reject), the app learns what sets them apart from what content search sees in each picture, across every folder. **Likely keepers first** in the sort menu orders any folder by it; **Likely keepers** and **Suggested rejects** in the filters (`taste:keep`, `taste:reject`) show only the pictures you have not judged yet that look like the ones you liked or rejected; and the metadata panel gives an unjudged picture's likely stars. It tests itself on ratings it was not shown and says how often it got them right; until it gets keepers above rejects two times in three it only sorts and suggests nothing. It is a small model fitted on the device in about a second and refitted only when your ratings change; nothing leaves the device. It needs content search's model, and learns only from pictures content search has looked at.
- **Prompt editor**: spelling is checked as you type, with corrections offered when the caret is in an underlined word (or on right-click). It knows an English word list, the words of prompts (`bokeh`, `sdxl`, `isometric`), every word used in two or more of the folder's prompts, and words you add. **Select a word or several and a slider appears under them** for their weight: drag it and the words become `(words:1.2)`, anywhere from 0.1 to 2.0 in steps of 0.05, starting from 1.0. With the caret inside a weighted group, the slider edits that group; the cross takes the weight off. `Ctrl` `↑` / `↓` nudge the weight by a step, as in ComfyUI. Weighted words are tinted, warmer the heavier.
- **Prompt Doctor** (in Remix, **Suggestions**, folded away until opened): what to change in the prompt, each with a button that does it and **Apply all**. A phrase prompt check does not see in the picture gets weighted up; phrases that make no difference to how you rate that model's pictures (say *masterpiece, best quality*), or that are common in your rejects, are offered for taking out; and phrases common in the pictures you like but missing from this prompt are offered for adding. Tap a suggestion's phrase to select it in the prompt, where the weight slider fine-tunes it. The numbers come from your own stars and flags (see *What works*), for the picture's model when enough of its pictures are rated.
- **Tap a phrase** in prompt check for one menu, the same wherever a phrase appears: **Fix this spot…**, **Weight up in Remix**, **Show pictures with this phrase**, **Copy phrase**.
- **Fix this spot** (from a phrase's menu, or **Find** in the mask editor, `F`): the mask editor shows where in the picture that phrase is, or where it would fit best, as a warm glow, from the content-search model looking at overlapping parts of the picture. **Spread** sets how far the mask reaches; **Add to the mask** (or, with Erase, **Take from the mask**) puts it in, to touch up with the brush. Opened from a phrase, Remix starts on image to image with the phrase weighted up.
- **Describe** (in the metadata panel, for a picture with no generation data, such as one shared in from a browser): only when asked, it describes the picture as phrases grouped by subject, setting, style and light, taken from what the picture model sees and from the phrases of your own prompts. Tap a phrase to leave it out or put it in; **Remix with this prompt** starts image to image from the picture, on the model your folder's pictures use most. Needs the content-search model.
- **What works** (a tab of the usage page): of the pictures you have rated or flagged that have prompts, the phrases more common among those you like (four or five stars, or kept) than those you don't (one or two, or rejected), the phrases more common among those you don't, and the settings that set them apart: CFG and step ranges, samplers, and each LoRA's strength. Each row has the share of keepers and of rejects, how many pictures it rests on (faded when too few to trust) and the best of them; tap it to see them. Narrow it to one model with the chip at the top.
- **Breed** (tick two to four pictures, then the hub button beside Compare, the menu, or `G`): new recipes mixed from theirs, phrases from each underlined in its parent's colour and new ones in blue (new words come only from rated pictures in the parents' folders and the folders above and below them, never from unrelated folders), with LoRA strengths, steps and CFG mixed too and a **Change** slider from *close to the parents* to *adventurous*. **Size** sets the size every picture is made at, with the same box, lock and slider as Remix, starting from the first picture's. Each comes with the stars you would likely give it, from the rated pictures that look most like what it describes. Tick the ones to make and **Render**: they go to your server like a remix, are saved beside the parent each is made on (`name_bred1.png`) and added to Remixes, where you can tick the best and breed again.
- **Best of the near-duplicates**: in *Near-duplicates only*, each group of all-but-identical pictures has a heading saying which one to keep and why (your stars, or the stars your taste suggests, how much of its prompt it shows, and which is sharpest), and that one wears a **Best** badge. **Tick all but the best** (over the grid, or in the menu for any ticked pictures) ticks the rest, ready to reject or delete.
- **Upscale** (`Shift` `U`): on the device, with no server and no upload. Pick Real-ESRGAN *general* (photos, renders) or *anime* (illustration, flat colour) and a size: 1.5×, 2×, 3×, 4×, 6×, 8×, 12× or 16×, as far as the picture's own size allows (the result may be up to 8192 pixels on a side and 40 megapixels), plus the largest it can be when that falls between steps. With several pictures the largest of them decides. The result is saved beside the original as `name_up2x.png`, put in the **Upscales** collection (made the first time), with **either an exact copy of the original's metadata** (its PNG text chunks, JPEG EXIF/XMP/comment segments or WebP EXIF/XMP chunks, byte for byte, so the upscale searches and remixes like the original) **or none at all**. These models need no prompt. Each model is a one-time download of 2.5 or 4.9 MB from the Real-ESRGAN releases on github.com. See [Upscaling](#upscaling).
- **Hires fix** (in the Upscale panel, **Then refine on a server**): the picture is upscaled on the device first, then sent to ComfyUI, InvokeAI or Forge / A1111 as image to image, with its own prompt, settings, LoRAs and seed, at its own size (**Same size**: nothing is upscaled on the device, the picture itself is sent, for one already generated large) or 1.25× to 5× its size, as far as the upscale made on the device goes (8192 pixels on a side and 40 megapixels; anything past 4096 on a side is sent in tiles, since the server only ever draws one tile at a time), and a low **denoising strength** (0.35 to start, 0.1 to 0.7). The server redraws it lightly at the larger size, so it adds real detail rather than sharpening what is there. When it is made larger, the device's upscale is made at the size the server redraws at and deleted as soon as it has been sent (it is never kept without the server's pass), and what the server makes is saved beside the original as `name_hires1.png` and put in the **Upscales** collection, and waited for the same way as a remix (across a restart too, on ComfyUI and InvokeAI). Several ticked pictures go one after another; one with no generation data is not refined, and nothing is kept for it. The server is the one that made the picture when it is set up, or else the first that is. Nothing is sent unless the switch is on.
- **New pictures** that arrive while a folder is open get a blue dot and a "3 new pictures" button over the grid that jumps to them. **Follow new pictures** (`N`, or ⋮) goes further and selects each one as it lands, in the focus view too, so the app can sit on a second screen while you generate.
- **Best rated** (on the usage page): models and LoRAs ranked by the average stars of their rated pictures, with how many are rated, kept and rejected, and their best three pictures.
- **Look up on Civitai**: right-click a model or LoRA in the metadata panel. By the hash A1111 and Forge save (the exact file), or else by file name, it shows the base model, the trigger words (tap to copy) and a link to its page. Only the hash or name is sent, and only when asked.
- **Presets**: parts of a recipe saved under a name (prompt phrases, a negative prompt, LoRAs, steps and CFG, size, model), from Remix, a picture's menu, the metadata panel or selected words. Tap one in Remix or Breed to apply it: what it adds shows in blue, and the same chip takes it off. A LoRA or model the server does not have is left out, and the app says so. Presets live in the app, not your picture folders, and go if it is uninstalled, so **Settings › Presets** exports them to a file to keep or share.
- **New picture** (the picture-with-a-plus button in the top bar, ⋮ › New picture…, or `Ctrl` `N`): the Remix panel with no picture behind it, to make one from a prompt, a model and settings alone. Choose the model first; the size starts at what its kind is made for (512 for SD 1.x, 768 for SD 2.x, 1024 for the rest) until you set one, and steps and CFG are left to the server unless you set them. Presets, wildcards, LoRAs, the audience aim and the face and hand pass work as in Remix. What comes back is saved in the open folder, named for the first words of its prompt (`a-red-fox-in-the_new1.png`), and added to a **New** collection of its own; the done button opens that collection with the new pictures picked out. The next new picture starts on the same server and model.
- **Model** (in Remix and New picture, once a server is reachable): tap it for the models on the server, **grouped by kind** (SD 1.x, SDXL, FLUX.1, Krea 2…), with a chip for each kind to show it alone and a search box. InvokeAI says each model's kind itself; for ComfyUI it is read from the file's own metadata, and for Forge (and any file that does not say) from its file and folder names. A model whose kind still cannot be told is listed under **Type not known** with **Set type**: say what it is once and the app remembers, for that model on every server. The kind of the model chosen shows beside its name, and **Add a LoRA** then lists only the LoRAs made for that kind (a LoRA that does not say what it is for can be given a type the same way). In Remix the list starts from the picture's own model, with a warning before sending if that one is not there; another model sends a graph built from the picture's settings.
- **Keyboard shortcuts**: `?` or `F1` lists them all.
- **Settings** (⋮, or `Ctrl ,`): general, grid and viewer options, Remix, Breed and Upscale defaults, notifications, text size, storage clean-up, how pictures are saved (PNG or JPEG XL, which is smaller and keeps the prompt and workflow, though servers and many other apps can't open it, so they are given a PNG), generation servers and how audience ratings are worked out, on one panel that works the same on a phone and a desktop.
- **Several at once**: each tile has a box in its top right corner; tap it to tick the picture (or `Ctrl`-click it, and `Shift`-click to tick a run, `Ctrl` `A` for all). Once one is ticked, a tap anywhere on a tile ticks or unticks it, and a bar over the grid says how many are ticked, with **Select all**, the menu for all of them (⋮) and a cross to untick them (`Esc` does too). The menu on any ticked picture then has only what works on many: **copy** them as files, **share** them (Android), **rate** them, **flag** them to keep or reject, add them to a **collection** (or take them out of the one being shown), **upscale** them (one after another, with how many are waiting on the round button in the corner) and **delete** them to the trash, after asking once. Remix and More like this are for one picture at a time. The keys `1`–`5`, `0`, `P`, `X`, `U`, `B`, `Shift` `U`, `Ctrl` `Shift` `C` and `Delete` act on all the ticked pictures too.
- **Audience** (Filters › *Audience*, or `audience:` in the search box): every picture gets a film-style rating, G, PG, PG-13, R or NC-17, for nudity and violence, and the grid can show only those up to a level ("up to PG-13"), with or without the ones not rated yet. *Rate by* picks what decides it: **its prompt** (instant, from the positive prompt only, never the negative where "nsfw" usually sits; a picture with no prompt is not rated), **what it shows** (content search's model scores the picture it has already looked at against a set of descriptions for each level, on the device; until a picture has been looked at it is not rated), or **the stricter of the two** (the default: a picture is only as safe as the less forgiving reading). Each tile shows its level in the bottom right corner (*Badges on tiles* turns them off). The metadata panel's **Audience** row opens to what the level rests on, the phrases of the prompt and the descriptions of the picture that set it, and **Set it yourself** overrides both; that level is kept in the folder's `.generativeview.json` with the stars and flags, so it travels with the folder. The picture reading is a small model's guess: it tells clean from explicit or gory well, and the PG-13 against R line less well. `examples/audience_probe` shows how its readings line up with the prompts' across a library, for tuning the bars in `core/src/audience.rs`.
- **Aim at an audience** (in Remix, **Audience**, folded away under the negative prompt; in Breed, **Audience** under *Mix*): pick the level the new pictures should have. Going down takes every part of the prompt that rates higher out (struck through in Breed's candidates) and adds words that keep it out to the negative prompt (`nsfw, nudity`, `blood, gore`…); going up takes those guard words back out of the negative prompt and weights up words already in the prompt that lean toward the level (`breasts` becomes `(breasts:1.75)` three levels up, `1.5` two, `1.3` one), and never adds a word. A prompt about a child or a teenager (by word, or an age under 18) is never aimed higher: nothing is lifted or weighted. **As written** puts the prompt back.
- **Near-duplicates** (Filters › *Near-duplicates only*, or `is:duplicate` in the search box): only the pictures that have an all-but-identical twin among those listed (the same seed run again, a LoRA nudged, a resave), each group side by side, so the weaker ones are easy to tick and delete. Pictures are compared by a small fingerprint of what they look like (made from the thumbnail, once, and kept), at the same shape; no model is needed. It works with any other search or filter: `is:duplicate rating:<3`.
- **Set as wallpaper** (Android, in the image menu): place the picture in a frame the shape of the screen by dragging and pinching, choose the home screen, the lock screen or both, and set it. On a Samsung Fold, also choose the main screen, the cover screen or both, each with a crop of its own. It starts on the screen in use, and says how much of the picture each screen uses, with a link to Upscale when that is less than the screen has.
- **Share in and out**: on Android, *Share…* in the image menu sends the file itself (one or many) to any app, generation data and all; and a picture shared *to* GenerativeView from a browser or a chat is saved, byte for byte, in `Pictures/GenerativeView/Shared` and opened in the focus view with its generation data beside it. On the desktop, drag a tile out of the window into a file manager, a browser's upload box or a chat to drop the file itself (all the ticked ones, if it is one of them).
- **Image menu**: right-click, or press and hold, an image in the grid or the focus view. **Copy image** puts the file itself on the clipboard, bytes untouched, so the generation data goes with it wherever you paste. The menu also copies the prompt and the file path.
- **Live**: images that appear, change or disappear while the folder is open show up in the grid and in search on their own.
- **Folder panel** on the left: a lazily loaded tree, plus a box to paste a path into.
- **Pinned folders**: right-click, or press and hold, any folder and choose "Pin this folder". Pinned folders are listed in a section at the top of the panel, under the path box, and wear a filled blue folder icon there and in the tree. Click one to jump to it; the same menu unpins it. Click the section's heading to fold it away.

| | |
| --- | --- |
| ![Stars, flags and a collection on real ComfyUI pictures](docs/screenshot-ratings.png) | ![The filter panel: rating, flag, models, LoRAs, prompts and more](docs/screenshot-filters.png) |
| Ratings, flags and collections, saved beside the pictures | Filters, with counts |
| ![The remix panel: a phrase weighted with the slider under it](docs/screenshot-remix.png) | ![Upscaling on the device, keeping the metadata](docs/screenshot-upscale.png) |
| Remix: select words, drag their weight | Upscale on the device, metadata kept or stripped |
| ![A smart collection listed with its count and showing, its filters as chips over the grid](docs/screenshot-smart-collections.png) | |
| Smart collections, saved beside the pictures, their filters as chips over the grid | |
| ![Models ranked by the stars of their pictures](docs/screenshot-best-rated.png) | ![Every keyboard shortcut](docs/screenshot-shortcuts.png) |
| Best rated models and LoRAs | `?` lists every shortcut |

Both panels collapse, and both resize by the grip on their inner edge (drag it past the panel's least width to shut it). On narrow screens, a phone or a Fold, they slide over the grid instead of sitting beside it, and keep their grips there, short of leaving no grid to tap. When the window is taller than it is wide — a tablet held upright, a window tiled to half the screen — the metadata panel moves under the grid or the focused image as a footer, with a top edge you can drag to resize it.

### Search syntax

| Type | Finds |
| --- | --- |
| `red fox` | images whose metadata has both words, `red` and `fox` |
| `"red fox"` | the exact phrase |
| `fox -snow` | `fox` but not `snow` |
| `fox*` | words that start with `fox`: `foxes`, `foxglove` (also `*fox` for words that end with it, `*fox*` for any that contain it) |
| `model:flux` | model name contains `flux` (also `lora:`, `name:`) |
| `prompt:fox` | the word `fox` in the prompt (also `neg:` for the negative prompt) |
| `seed:1234` | seed starts with `1234` |
| `source:comfyui` | made with that tool (`invokeai`, `a1111`, `forge`, …) |
| `sampler:euler` | sampler name contains `euler` (also `scheduler:`) |
| `steps:30` | exactly 30 steps (also `cfg:7`, where `7` and `7.0` are the same) |
| `size:1024x1024` | image dimensions contain `1024x1024` |
| `loraweight:="detail_xl.safetensors@0.8"` | used that LoRA at that strength (`\|` between several) |
| `date:2026-10` | file dated that month (also `date:2026-10-09`, `date:2026`, and `date:2026-10-01..2026-10-07` for a range) |
| `rating:4` | exactly four stars (also `rating:4+` or `rating:>=4`, `rating:<3`, `rating:2..4`, `rating:none` for unrated, `rating:any`) |
| `flag:keep` | flagged to keep (also `flag:reject`, `flag:none`, and `flag:keep\|none`) |
| `collection:fox` | in a collection whose name contains `fox` (`collection:="Night city"` for that one) |
| `fullprompt:="a red fox"` | that whole prompt, give or take case and spacing (also `fullneg:` for the negative prompt) |
| `similar:"/path/to/a.png"` | pictures that look like that one, most alike first |
| `is:duplicate` | only pictures with a near-duplicate among the results, each group together |
| `audience:..pg13` | rated PG-13 or lower (also `audience:r` for exactly R, `audience:r..` for R and up, `audience:none` for not rated yet, and `audience:..pg13\|none` for both; see *Audience*) |
| `taste:keep` | pictures not rated or flagged yet that look like the ones you liked (also `taste:reject`; see *Your taste*) |

Matching is case-insensitive, and in prompts it is by whole word: `fox` finds `a red fox`, `fox's` and `red_fox`, but not `foxglove` or `firefox`, and `lond` does not find `blonde` (`*lond*` does). Names are not made of words in the same way, so in the names of files, models and LoRAs a search only has to start where a word starts: `flux` finds `flux1-dev.safetensors` and `dev` does too, but `lux` does not. The fields that name one of those (`model:`, `lora:`, `name:`, `sampler:`) match any part of it.

**Best match first.** While you are searching, results are ordered by how well they match rather than by date:

1. images with the words in their prompt: first those where the words you typed stand together, then by how early the prompt gets to them and how often it repeats them;
2. images that only have them in a file, model or LoRA name, and then in a setting;
3. images that only have them in the negative prompt.

Equally good matches, and searches where nothing can match better or worse (`model:=…`, `date:…`), stay in the folder's own order. The sort menu offers **Best match first** whenever there is a search; pick another order there and searches keep it until you switch back.

Put `=` after the colon to match a whole value instead of part of one. This is what the "Show only images…" menus and the usage page write for you:

| Type | Finds |
| --- | --- |
| `seed:=1234` | that seed and no other |
| `model:="flux1-dev.safetensors"` | images made with exactly that model, whatever it was used as |
| `lora:=detail_xl lora:=inkwash` | images that use both LoRAs, at any strength |
| `sampler:=euler`, `size:=1024x1024`, `name:=a.png` | the whole sampler name, size or file name |
| `model:="flux1-dev.safetensors\|sdxl_base.safetensors"` | either model: `\|` between whole values means any of them |

### Content search

Content search uses a CLIP model: a network that turns a picture and a description into numbers that agree when one matches the other. GenerativeView uses [CLIP ViT-B/32 trained on DataComp-1B](https://huggingface.co/laion/CLIP-ViT-B-32-DataComp.XL-s13B-b90K) by LAION with OpenCLIP (MIT licence): the size and speed of the original CLIP ViT-B/32, and well ahead of it (72.7 % against 63.3 % on the usual ImageNet zero-shot test). Earlier versions used TinyCLIP ViT-40M/32 (59.8 %); updating removes it and embeds the pictures afresh with the new model.

- **The model is not in the app.** The first time you switch content search on, a banner offers to download it: three files, 605 MB, from huggingface.co into the app's data folder (`models/datacomp-clip-vit-b-32`). It comes in OpenCLIP's layout, which the app rewrites once, in a few seconds, as `config.json` and `model.safetensors`. The pictures and what you type never leave the device. (The app's other uses of the network are the upscale models, a Civitai lookup when you ask for one, and sending a remix to your own servers.) On Android this is what the app's network permission is for. To do without it, copy `open_clip_config.json`, `tokenizer.json` and `open_clip_model.safetensors` from that page into the folder yourself, then press Download in the banner: files already there are not fetched again, and the model is rewritten as above.
- **Pictures are looked at once.** With content search on, the app works through the open folder in the background, newest pictures first, and remembers what it saw in `vectors.db` beside the index (about 1 KB per picture). Searches answer from whatever has been looked at so far and fill in as the rest is done. It uses half the machine's cores and the small thumbnails the grid already made. On one core of a cloud VM a picture took 65 to 80 ms; a tablet will be slower, so a first pass over thousands of pictures there takes a while.
- **What you get back** is the pictures that match, best match first, and nothing when none does. The model's scores have no fixed scale, so each picture is measured against itself: the app scores it against a few hundred everyday words (`woman`, `forest`, `sword`, `car`…, in `core/src/clip/everyday.txt`), most of which are *not* in any given picture, and a description matches when it scores well clear of that ordinary run.
- **It is still a judgement, not a lookup.** The model is good at what a picture is of, and weak at small details, counting and text. In a folder where every picture is of much the same thing it tells them apart poorly: it can say "a person, not a landscape" far more reliably than which detail of the person is in view. So a search can miss a picture where the thing is small, and can include one that only resembles it. Where the bar sits is one constant, `CLEAR` in `core/src/clip/mod.rs`, set from measurements on a real library; `cargo run --release --example content_probe -- ~/.local/share/com.jrufer.generativeview "/your/folder"` prints the same measurements for a library you have already searched, using its prompts as a rough answer key.
- A pinned search remembers which kind it is, and "Show only images…" filters always switch back to the metadata search.

The model runs on the CPU in the Rust core (`core/src/clip`): no GPU, no extra libraries. Its arithmetic is checked in the tests against the reference implementation in Hugging Face's `transformers` on a small model with made-up weights (`core/tests/fixtures/clip_mini`).

### Keyboard

| Key | Grid | Focus view |
| --- | --- | --- |
| Arrows, `W` `A` `S` `D` | move selection | previous / next image |
| `Enter`, `Space` | open image | back to grid |
| `Esc` | untick the ticked pictures, or clear the selection | back to grid |
| `Ctrl`-click, `Shift`-click | tick a picture, or a run of them | |
| `Ctrl` `A` | tick every picture listed | |
| `Home` / `End`, `PgUp` / `PgDn` | jump | jump |
| `Ctrl` `F` or `/` | search | |
| `Ctrl` `C` | copy the selected image's prompt | same |
| `Ctrl` `Shift` `C` | copy the selected image itself (or every ticked one) | same |
| `Ctrl` `+` / `-` | tile size | |
| `I` or `]` | toggle metadata panel | same |
| `[` | toggle folder panel | |
| `C` | thumbnails cropped to fill / whole image | |
| `F5` | rescan the folder | |
| `1`–`5`, `0` | rate the selection (the same number again clears), clear | same |
| `P` / `X` / `U` | flag to keep / reject / clear the flag | same |
| `B` | add to a collection | same |
| `L` | more like this | same |
| `R` | remix | same |
| `V` | compare the ticked pictures (two to four) side by side | |
| `G` | breed new pictures from the ticked ones (two to four) | |
| `Shift` `U` | upscale | same |
| `F` | filters | |
| `N` | follow new pictures | same |
| `?` or `F1` | list every shortcut | same |

In the prompt editor, `Ctrl` `↑` / `↓` change the weight of the selected words.

### Metadata it reads

| Tool | Where it looks |
| --- | --- |
| ComfyUI | `prompt` / `workflow` PNG chunks; EXIF in WebP and JPEG; tags in MP4, MOV and WebM (ComfyUI's own video nodes and VideoHelperSuite) |
| InvokeAI | `invokeai_metadata` (v3 and later) and `sd-metadata` (v2) |
| A1111 / Forge | `parameters` PNG chunk; EXIF UserComment in JPEG and WebP; the stealth-pnginfo extension's copy in the alpha channel |
| NovelAI | `Description`, `Source` and `Comment` PNG chunks; EXIF in WebP; the copy NovelAI hides in the alpha channel, when a site or app has stripped the rest |
| Cameras and photo editors | EXIF, XMP and the ICC profile in JPEG, PNG, WebP and JPEG XL, and IPTC in JPEG, for pictures with none of the above |
| Also | SwarmUI and Fooocus. Anything unrecognised still appears under "Raw metadata". |

NovelAI pictures show the model (V5, V4.5… with its hash), seed, steps, CFG, sampler, schedule, size and generation time, plus SMEA, Decrisp, Variety+, vibe transfer and character reference when used; NovelAI's own sampler switches stay in the raw Comment block. A V4-or-later picture's **characters** each get their own prompt block, with where in the picture they were placed, and search, audience ratings and prompt checks read them along with the base prompt. Remix, Breed, presets and the hires fix send other servers one prompt in their syntax: the characters folded in after the base prompt, `source#`/`target#`/`mutual#` marks taken off, `{word}` and `[word]` as `(word:1.05)` and `(word:0.95)` per brace, `1.3::words::` as `(words:1.3)`, words NovelAI weighed below zero moved to the negative prompt, and literal brackets escaped. The NovelAI model itself is only on NovelAI's servers, so Remix warns and lets you pick one of the server's models, as with any model the server does not have.

ComfyUI has no fixed schema, so prompts and settings are found by walking the graph back from the sampler. That handles custom samplers, ControlNet, prompt-concatenation and primitive nodes, rgthree's Power Lora Loader and similar; an unusual custom node may still be missed. The full node list and raw JSON are always there to fall back on.

### Notes files

Ratings, flags and collections are kept in a file called `.generativeview.json` in each folder that has any, beside the pictures they are about, along with the smart collections saved in that folder:

```json
{
  "generativeview": 1,
  "images": {
    "ComfyUI_00012_.png": { "rating": 4, "flag": "keep", "collections": ["Night city"] }
  },
  "smart": [
    { "name": "Best flux", "query": "model:=flux1-dev.safetensors rating:>=4" }
  ]
}
```

A smart collection's `query` is ordinary search text ([Search syntax](#search-syntax)); editing it by hand works too.

The file is small, readable, and written whole (to a temporary file that is then renamed over it), so a sync tool such as Syncthing never sees half of one. Every change reads the file first and changes only the pictures it is about, so notes made on two machines are merged rather than lost, and anything else in the file (fields from a newer version, or another tool) is kept as it is. A picture with no stars, flag or collections has no entry; a folder with none has no file. The app keeps a copy in its index for searching, which it rebuilds from the files whenever they change.

### Upscaling

The upscaler is Real-ESRGAN's compact model (SRVGGNetCompact, BSD-3-Clause), run on the CPU by the Rust core (`core/src/sr`), which reads the project's own `.pth` files directly: a small zip-and-pickle reader that understands state dicts and refuses anything else, so nothing in the file is ever run. Its output is checked against an independent NumPy implementation of the same network, to within one level in 255 (rounding).

A picture is upscaled in 160-pixel tiles with a 12-pixel margin that is thrown away, so tiles meet without seams; each layer is one matrix multiplication per tile, using all cores. On two cores of a cloud VM a 256 × 256 picture took six seconds at 4×; a desktop with more cores is proportionally quicker, a tablet slower. Any size up to 4× is the model's 4× brought down tile by tile as it is drawn (each output pixel the average of the model's pixels under it), which keeps the detail the model added and holds no more than the result in memory; past 4× the model runs again on its own result. Transparency is enlarged plainly alongside. Upscales run in the background and show on the round button in the corner; tap it for their progress and a way to stop each. When they are done the button turns to a tick that goes to them. `cargo run --release --example upscale_check -- MODEL.pth in.png out.png` runs one from the command line.

## Install

Every merge to `main` is built, tested and published under [Releases](https://github.com/JRufer/GenerativeView/releases) as `build-<n>`. Grab the newest:

- **Linux**: `GenerativeView-x86_64.AppImage`. Make it executable and run it:

  ```sh
  chmod +x GenerativeView-x86_64.AppImage
  ./GenerativeView-x86_64.AppImage            # or: ./GenerativeView-x86_64.AppImage /path/to/folder-or-picture
  ```

  `generativeview-linux-x64.tar.gz` is the same app as a plain folder; run `bundle/install.sh` to install it under `~/.local` with a menu entry.

  **Opening pictures from the file manager**: the first time the AppImage runs, it adds itself to the desktop's programs (a menu entry in `~/.local/share/applications`, pointing at wherever the AppImage is), so PNG, JPEG, WebP, GIF, BMP and JXL files offer it under **Open With**; `install.sh` does the same for the folder install. **Settings › General › Open pictures with GenerativeView › Make default** makes it what a double-click opens. A picture opened that way opens its folder, with that picture in the focus view and its generation data beside it: swipe or use the arrow keys to step through the rest of the folder, or go back to see the whole folder in the grid. Opening a picture this way doesn't change the folder the app reopens next time. Each double-click starts its own window. If AppImageLauncher or Gear Lever already manages the AppImage, the app leaves the menu entry to them. Move the AppImage and run it once from the new place to update the entry.

- **Android**: `GenerativeView-arm64-v8a.apk` for tablets and phones. Sideload it.

**Linux**: the AppImage runs on Ubuntu 22.04, Debian 12, Arch / CachyOS and anything newer (x86_64), on Wayland or X11. It needs GTK 3, which desktops already have, and `ffmpeg` for video thumbnails. It plays video with the system's `mpv` library when there is one and brings its own when there isn't. The `.tar.gz` folder doesn't bring one, so with it install `mpv` too. On CachyOS / Arch:

```sh
sudo pacman -S --needed gtk3 mpv ffmpeg
```

On Ubuntu / Debian: `sudo apt install ffmpeg` (and `mpv` for the `.tar.gz`).

**Android**: on first launch tap **Allow access** and turn on "All files access" for GenerativeView; it needs real folder paths to scan and watch, which Android only gives through that permission. (That permission is also why this is a sideload app rather than a Play Store one.)

### Updates

A build installed from Releases looks for a newer `build-<n>` a little after it starts, and every six hours while it stays open, and says so at the foot of the window when there is one. Nothing installs until you tap **Install** (in that message, **Settings › Updates**, or **⋮ › About**). **Settings › Updates** lists every build newer than the one installed, with what each changed, and any of them can be installed from there. Turn the checks off with **Settings › Updates › Check for updates**.

- **Android**: the APK for the device is downloaded, checked against the SHA-256 GitHub lists for it, and handed to Android's installer, which asks before it updates. The first time, Android asks you to allow GenerativeView to install apps.
- **Linux, AppImage**: the new AppImage is downloaded beside the running one, checked, and moved over it. **Restart** starts it; otherwise it runs next time. The folder the AppImage is in has to be writable. The `.tar.gz` install opens the release page instead.
- **Windows, macOS**: the release page opens.

Tagged releases (`v0.1.0`) and builds made from source don't look.

### Signing key

Android only installs an update over an existing app if both are signed with the same key and the new one has a higher version code. Every build's version code is its CI run number, so it always goes up; the key is what has to stay the same. Until the repository has a key of its own, each CI run signs with a throwaway one (the run says so in a notice), and Android refuses the update with "App not installed" until the old one is uninstalled. To fix that once and for all:

```sh
keytool -genkeypair -keystore generativeview.jks -storetype PKCS12 -alias generativeview \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=GenerativeView" -storepass 'choose-a-password'

base64 -w0 generativeview.jks | gh secret set ANDROID_KEYSTORE_BASE64 --repo JRufer/GenerativeView
gh secret set ANDROID_KEYSTORE_PASSWORD --repo JRufer/GenerativeView --body 'choose-a-password'
```

Or, on github.com: **Settings › Secrets and variables › Actions › New repository secret**, once for `ANDROID_KEYSTORE_BASE64` (the output of `base64 -w0 generativeview.jks`) and once for `ANDROID_KEYSTORE_PASSWORD`.

Keep `generativeview.jks` somewhere safe and out of the repository: a key that is lost means one more uninstall. Builds from then on all carry that signature, so a new APK installs straight over the last one, keeping the app's settings, index and thumbnails. The build that is installed when the key is first set up was signed with a throwaway key, so uninstall it one last time.

## Build from source

You need Flutter 3.47 or newer and a Rust toolchain.

### Linux

```sh
sudo pacman -S --needed clang cmake ninja pkgconf gtk3 mpv ffmpeg rustup   # CachyOS / Arch
flutter build linux --release      # also runs `cargo build --release` for the core
tool/install-linux.sh              # optional: install to ~/.local with a menu entry
tool/build-appimage.sh             # optional: wrap the bundle as a single-file AppImage
```

`generativeview /path/to/folder` opens that folder directly.

### Windows

```sh
flutter build windows --release    # CMake automatically builds gvcore.dll
```

The release bundle is produced in `build/windows/x64/runner/Release/` with `generativeview.exe` and `gvcore.dll`.

### macOS

```sh
tool/build-macos-core.sh           # builds universal (arm64 + x86_64) libgvcore.dylib
flutter build macos --release
```

The release bundle is produced in `build/macos/Build/Products/Release/generativeview.app`.

### Android

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk
export ANDROID_NDK_HOME=/path/to/android-sdk/ndk/<version>

tool/build-android-core.sh arm64-v8a          # builds libgvcore.so into android/app/src/main/jniLibs
flutter build apk --release --split-per-abi
```

Run `tool/build-android-core.sh` again whenever something under `core/` changes.

## How it works

```
lib/        Flutter UI (Dart)
core/       Rust library: metadata parsing, index, file watching, thumbnails, content search
```

The UI talks to the core through a small hand-written `dart:ffi` layer (`lib/src/core/native_core.dart` ↔ `core/src/ffi.rs`). Every call is asynchronous, so the UI thread never waits on disk.

- **Metadata** is read without decoding pixels: the core walks the file's chunk or box structure and pulls out the text. Indexing ten thousand PNGs for the first time took about a second on a two-core test machine; reopening the folder took under a tenth of a second.
- **The index** is one SQLite file holding a row per image and its lower-cased search text. Opening a folder answers from the index at once, then compares it with the disk and parses only what is new or changed.
- **Live updates** come from file-system notifications, with a cheap check of folder timestamps every few seconds as a backstop for storage that sends none (Android shared storage, network mounts).
- **Thumbnails** are generated in two sizes on demand, newest request first, and cached on disk. Requests for tiles that scrolled away are dropped. The rest of the folder is pre-rendered in the background at low priority.
- **Grid data** crosses to Dart as one packed buffer that is read in place, so listing ten thousand items costs no parsing.
- **Content search** keeps one vector per picture, filed under the picture's path, date and size like a thumbnail. A search embeds the description (about 20 ms) and takes one dot product per picture. What is ordinary for a picture (its scores against the everyday words) is worked out the first time it is searched in a session and kept in memory: about a quarter of a second for 1,500 pictures on two cores, model loading included.
- **Whole words and best match** are two small SQL functions in the core, run only over the images whose text contains what was typed at all: searching ten thousand images and ordering them takes about 10 ms on the same test machine.
- **Exact filters and usage counts** read one more text column beside the search text: a line per model, LoRA and setting. Counting what ten thousand images were made with is one pass over it (about 35 ms on the same test machine), and indexing is no slower for it.

The index lives in `~/.local/share/com.jrufer.generativeview` and thumbnails in `~/.cache/com.jrufer.generativeview` (on Android, in the app's own storage). The thumbnails and the image index are caches of what is on disk and are rebuilt if deleted; so is `vectors.db`, though rebuilding it means looking at every picture again. The index file also holds your settings, pinned folders and pinned searches, so deleting it resets those.

## Development

```sh
cd core && cargo test                                    # parsers, index, watcher, thumbnails
cargo run --release --example dump -- image.png          # print what the core reads from a file
cargo run --release --example bench -- /path/to/folder   # time indexing, search and thumbnails
cargo run --release --example content_probe -- DATA DIR  # how content search rates a library (see above)

(cd core && cargo build --release) && flutter test       # the real UI against the real core
xvfb-run -a flutter test integration_test -d linux       # the built app in a virtual display
```

`flutter test` drives the actual app against the actual Rust library on a folder of generated images: it searches, opens the metadata panel, copies values, steps through the focus view and checks that added and deleted files appear and disappear. CI runs the same flow against the built Linux app in a virtual display and against the APK on an emulated Android tablet (`tool/ci-android-emulator.sh`). There it also copies an image and reads the clipboard back (as the picture on Linux, through the clipboard's content address on Android) to check that the file arrives byte for byte; where `xclip` is installed, the Linux run asks from outside the app as well.

Set `GV_SCREENSHOT_DIR` to have the tests save a PNG of each stage, and `GV_SAMPLE_DIR` to point `test/gallery_test.dart` at a folder of your own images.

For guidelines on keeping features, path logic, native runners, and tests synchronized across Linux, Windows, macOS, and Android, see the [Cross-Platform Architecture & Synchronization Guide](docs/cross-platform-sync-guide.md).

## Known limits

- Dark theme only.
- Video thumbnails on Linux need `ffmpeg` on the `PATH`; without it videos show a placeholder tile.
- Video metadata is read from MP4, MOV and WebM. Animated WebP and GIF play in the focus view.
- Nothing in the app deletes, moves or edits your pictures unless you ask it to delete them (and then they go to the trash where there is one). It writes files into your folders only when you ask: `.generativeview.json` notes files, upscaled copies and remixes beside their originals, pasted pictures, and pictures shared to the app on Android.
- Near-duplicates are found by what the pictures look like, roughly: two different pictures that are mostly one smooth gradient of the same colours can be taken for twins, and a twin cropped or turned on its side is not found. The first look at a large folder takes a moment while the fingerprints are made.
- Dragging tiles out of the window works on Linux (X11 and Wayland), Windows and macOS; on Android use Share instead.
- A remixed prompt is put into a ComfyUI or InvokeAI workflow by finding the text the prompt was read from. Where a workflow builds its prompt from several pieces (concatenation nodes, wildcards), an edited prompt cannot be placed and the app says so; an unchanged one is still sent.
- The spelling check is English.
- Image to image on InvokeAI for a picture made elsewhere uses a graph built from its settings, so it is for SD 1.x, SD 2.x, SDXL and Krea 2 models; pictures made in InvokeAI use their own graph and work with any model. A ComfyUI workflow can start from a picture only if it starts from an empty latent and its sampler has a denoise setting (or is a KSampler (Advanced)).
- The taste model learns from what the pictures show, not from their prompts or settings, and is only as good as the ratings it has: a folder where you have rated very different things for the same reason teaches it little.
- Whether a pasted image keeps its generation data is up to the program you paste into. File managers, and anything that takes the copied *file*, get it untouched; a program that takes the *picture* and re-encodes it (browsers do, for images pasted into a web page) drops the data.
- LoRA and model names are compared as written in each file, so the same LoRA saved as `style/inkwash.safetensors` by ComfyUI and as `inkwash` by A1111 counts as two.

## License

GenerativeView is free and open-source software under the [MIT License](LICENSE), © 2026 Joshua Hamilton Rufer.

It is built on the work of many open-source projects, each under its own licence; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). In the app, **More (⋮) → About GenerativeView** credits and links them all, and **Open-source licences** there shows every licence text in full. After changing the Rust core's dependencies, run `tool/gen-licenses.py` to refresh the notices (CI checks this).

Made by [Josh Rufer](https://github.com/JRufer) · [jrufer.com](https://jrufer.com)
