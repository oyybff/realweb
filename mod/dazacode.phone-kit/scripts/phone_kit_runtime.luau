-- phone-kit runtime (VISE Luau). MIT OR Apache-2.0.
--
-- Puts a tile on the iFruit home screen for each phone-kit app, and while one is open draws
-- the web host's newest frame on the handset's own screen (a render target swapped in for the
-- phone's, then given back). The d-pad, A, B, X and Y go to the page instead of the game.
-- The way a render target is put on the handset was worked out by vise-trailer
-- (bagelshootingvertigo) and Palmshift (Piixell); this is our own code for it.
--
-- Game calls from pages (`phone.call(fn, ...)`): the runtime answers the built-in ones below;
-- any other is emitted as a `phone_kit.call` event {id, app, fn, args} for a mod's own script,
-- which answers with vise.events.emit("phone_kit.reply", {id = id, ok = true, v = value}).
-- `phone.emit(name, v)` in a page arrives as `phone_kit.app` {app, name, v}; a script sends
-- an event to the open page with vise.events.emit("phone_kit.to_page", {name = ..., v = ...}).

local D = require("ui_kit_draw")
local N = vise.native
local phone = vise.gameui.phone

local VERSION = "0.3.2"
local W, H = 1035, 1809
local RT_FORMAT = 28 -- what Palmshift and vise-trailer allocate with
local MAX_TILES = 8 -- VISE's limit for added tiles
local KEEP_FRAMES = 2 -- frames kept loaded behind the newest
local WARM_DRAWS = 3 -- draws into a new render target before it goes on the handset
local CALL_TIMEOUT = 5
-- The game draws a frame or two behind scripts: after the phone has its own screen back, ours and
-- the last frames stay alive this long before they are freed, and controls stay blocked this long
-- after an app closes so the button that closed it does not also reach the phone.
local SETTLE = 0.5
local BLOCK_AFTER = 0.3

-- Controls the phone's own screens and the player react to, taken from the game while an app
-- is open (the list Palmshift found).
local BLOCK = {
	0x911CB09E, 0x0DC15ADD, 0x6319DB71, 0x4403F97F, 0xB1DA5574, 0x05CA7C52,
	0xAD7FCC5B, 0x1AF81D9E, 0xA65EBAB4, 0x65F9EC5B, 0x82A9B758, 0xDEB34313,
	0x43DBF61F, 0x37933367, 0xC7B5340A, 0x308588E6, 0x22A3B800, 0x156F7119,
	0xD596CFB0, 0x771D6E13, 0x7C0162C0, 0x4CF871D0,
}
local REPEAT_DELAY, REPEAT_EVERY = 0.35, 0.07 -- a held d-pad button repeats, like a menu list
local held = {} -- d-pad button -> time of its next repeat

local function log(s: string) vise.log("[phone-kit] " .. s) end
local function to_host(msg) vise.events.emit("phone_kit.to_host", msg) end
local function call(name: string, sig: string, ...) return N.call(name, sig, ...) end
local function valid(e) return type(e) == "string" and N.handle_valid(e) end

-- ---- state ----------------------------------------------------------------------------
local apps = {} -- id -> {label, icon, tile, icon_key}
local tile_app = {} -- tile id -> app id
local host_ok = true
local native_input_mode = false
local native_cursor = { inside = false, x = 0.5, y = 0.5, buttons = 0, seq = 0 }
local cursor_scale = 2 -- pointer size chosen on RealWeb's home page: 2 = default (2X), 1 = half (1X)
local hello_at = -1
local pending_open: string? = nil -- tile pressed while host is restarting
local pending_open_at = 0

local open_app: string? = nil -- the app on screen
local opened_at = 0
local closing = false
local close_started_at = 0
local block_until = 0
local frames = {} -- loaded frames, oldest first: {key, name, seq}
local unreleased = {} -- picture keys VISE refused to release yet
local newest_seq = 0
local pending_frame = nil -- newest host frame not decoded yet: {path, seq}
-- Frame-budget guard. Decoding a 1035x1809 JPEG on the game thread costs roughly 10-20 ms.
-- When consecutive render ticks already take longer than the 30 fps budget, decoding every
-- tick pushes the game down to about 20 fps (which also makes DLSS frame generation smear the
-- page). In that state decode at most every other tick: the newest frame is kept pending and
-- decoded on the next tick, so the game, input and WebView2 recover; it resumes automatically
-- as soon as ticks fit the budget again.
local BUDGET_SLOW_TICK = 0.038 -- seconds between render ticks above which the game is missing its budget
local last_tick_at = 0
local last_decode_tick = false
local last_budget_log = -100

local rt = { id = nil, entity = nil, original = nil, attached = false, confirmed = false, draws = 0, restoring = false }
local calls = {} -- id -> {app, at}: calls waiting for another script's answer
local queued = {} -- built-in calls to run on the next tick (natives only work inside vise.on_tick)

-- ---- pictures -------------------------------------------------------------------------
local function release(key: string)
	local ok, done = pcall(vise.gameui.picture_release, key)
	if not (ok and done == true) then table.insert(unreleased, key) end
end

local function retry_releases()
	if #unreleased == 0 then return end
	local still = unreleased
	unreleased = {}
	for _, key in still do release(key) end
end

local function drop_frames()
	for _, f in frames do release(f.key) end
	frames = {}
end

-- Decode at most one frame per render tick, and only the newest one received since the
-- last tick. Host captures can arrive faster than the game ticks; decoding every queued
-- JPEG spent 7.5 MB of RGBA work on frames that were replaced before they could be drawn.
local function on_frame(path: string, seq: number)
	if not open_app then return end
	local name = "pk_frame_" .. seq
	local ok, key, why = pcall(vise.gameui.picture_load, path, name)
	if not ok or type(key) ~= "string" then
		log("frame " .. seq .. " not loaded: " .. tostring(if ok then why else key))
		return
	end
	for _, f in frames do
		if f.key == key then return end -- VISE gave back a cached picture: keep the one we have
	end
	table.insert(frames, { key = key, name = name, seq = seq })
	while #frames > KEEP_FRAMES + 1 do
		release(table.remove(frames, 1).key)
	end
end

-- ---- the handset's screen -------------------------------------------------------------
local function handset()
	local ped = call("PLAYER::PLAYER_PED_ID", "->h")
	if not valid(ped) then return nil end
	local model = call("MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED", "h->u32", ped)
	if type(model) ~= "number" or model == 0 then return nil end
	for _, native in { "ENTITY::_GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND", "ENTITY::_GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND" } do
		local e = call(native, "h->h", ped)
		if valid(e) and call("ENTITY::GET_ENTITY_MODEL", "h->u32", e) == model then return e end
	end
	return nil
end

local function screen_of(e) return call("HUD::_GET_ENTITY_RENDER_TARGET_ID", "h,i32->i32", e, 0) end
local function set_screen(e, id) return call("GRAPHICS::_UPDATE_RENDER_TARGET_ON_ENTITY", "h,i32,i32->i32", e, 0, id) end

-- Gives the phone its own screen back and frees ours. True when done (the game can take a few
-- ticks to report the swap back; until then this is called again).
local function give_back(): boolean
	if not rt.id then return true end
	if rt.attached and valid(rt.entity) then
		local now = screen_of(rt.entity)
		if not rt.restoring and (now == rt.id or now == rt.original or type(now) ~= "number" or now <= 0) then
			set_screen(rt.entity, rt.original)
			rt.restoring = true
			now = screen_of(rt.entity)
		end
		if rt.restoring and now ~= rt.original then return false end
	end
	local now = vise.time.clock()
	if not rt.settle then
		rt.settle = now + SETTLE
		return false
	end
	if now < rt.settle then return false end
	call("GRAPHICS::_DEALLOCATE_RENDER_TARGET", "i32->", rt.id)
	rt = { id = nil, entity = nil, original = nil, attached = false, confirmed = false, draws = 0, restoring = false }
	return true
end

-- The webpage itself is a captured JPEG. Draw a conventional arrow pointer afterwards
-- in the game's render-target pass, so it never waits for WebView2/CDP/screencast.
-- The pointer is a small transparent PNG (white face, black outline, classic arrow with
-- the tip at the picture's top-left pixel = the hot spot) next to this script in
-- scripts/phone_kit/cursor.png. It is drawn in the UI kit's coordinate space — the same
-- one the page frame is drawn in: D.width() x D.height() (1080-high units, ~618 wide
-- here). It must NOT be placed with render-target pixel values (1035x1809): that put the
-- visible tip far right/below the point the page actually received clicks at.
local CURSOR_PATH, CURSOR_NAME = "phone_kit/cursor.png", "pk_cursor"
local CURSOR_HEIGHT = 62 -- UI units tall at 2X: 62 / 1080 * 1809 = 104 RT px (~35 CSS px on 345x603)
local CURSOR_ASPECT = 86 / 128 -- picture width / height
local cursor_picture = nil -- Picture once loaded; false when the picture could not be loaded

local function cursor_image(): any?
	if cursor_picture == false then return nil end
	if cursor_picture ~= nil then return cursor_picture end
	local ok, pic = pcall(D.picture, CURSOR_PATH, CURSOR_NAME)
	if ok and type(pic) == "table" then
		cursor_picture = pic
		return pic
	end
	cursor_picture = false
	log("cursor picture " .. CURSOR_PATH .. " not loaded: " .. tostring(pic))
	return nil
end

-- Fallback for a missing cursor.png: the same pointer as horizontal spans per row in
-- 0..1 of the picture box ({start, width} fractions); black silhouette, then white face.
local CURSOR_SILHOUETTE = {
	{{0.0, 0.093}}, {{0.0, 0.18}}, {{0.0, 0.273}}, {{0.0, 0.366}}, {{0.0, 0.459}},
	{{0.0, 0.552}}, {{0.0, 0.634}}, {{0.0, 0.727}}, {{0.0, 0.82}}, {{0.0, 0.913}},
	{{0.0, 1.0}}, {{0.0, 0.971}}, {{0.0, 0.82}}, {{0.0, 0.669}}, {{0.0, 0.669}},
	{{0.0, 0.703}}, {{0.0, 0.733}}, {{0.0, 0.273}, {0.337, 0.43}}, {{0.0, 0.203}, {0.372, 0.424}},
	{{0.0, 0.14}, {0.401, 0.43}}, {{0.0, 0.064}, {0.43, 0.43}}, {{0.459, 0.436}},
	{{0.494, 0.43}}, {{0.523, 0.413}}, {{0.558, 0.297}}, {{0.587, 0.163}},
}
local CURSOR_FACE = {
	{}, {}, {{0.064, 0.035}}, {{0.064, 0.128}}, {{0.064, 0.227}}, {{0.064, 0.32}},
	{{0.064, 0.395}}, {{0.064, 0.494}}, {{0.064, 0.587}}, {{0.064, 0.68}},
	{{0.064, 0.762}}, {{0.064, 0.674}}, {{0.064, 0.523}}, {{0.064, 0.483}},
	{{0.064, 0.512}}, {{0.064, 0.227}, {0.372, 0.233}}, {{0.064, 0.157}, {0.401, 0.238}},
	{{0.064, 0.081}, {0.43, 0.244}}, {{0.465, 0.238}}, {{0.5, 0.233}}, {{0.523, 0.238}},
	{{0.558, 0.238}}, {{0.593, 0.233}}, {{0.622, 0.157}}, {}, {},
}

local function draw_cursor_fallback(x: number, y: number, w: number, h: number)
	local rh = h / #CURSOR_SILHOUETTE
	for i, spans in CURSOR_SILHOUETTE do
		local yy = y + (i - 1) * rh
		for _, s in spans do D.rect(x + s[1] * w, yy, s[2] * w, rh + 0.3, { 0, 0, 0, 1 }) end
	end
	for i, spans in CURSOR_FACE do
		local yy = y + (i - 1) * rh
		for _, s in spans do D.rect(x + s[1] * w, yy, s[2] * w, rh + 0.3, { 255, 255, 255, 1 }) end
	end
end

local function draw_native_cursor()
	if not native_input_mode or not native_cursor.inside then return end
	local uw, uh = D.width(), D.height()
	local x = math.clamp(native_cursor.x, 0, 1) * uw
	local y = math.clamp(native_cursor.y, 0, 1) * uh
	local h = CURSOR_HEIGHT * (if cursor_scale == 1 then 0.5 else 1) -- 2X default; 1X halves width and height
	local w = h * CURSOR_ASPECT
	local pic = cursor_image()
	if pic then
		D.image(pic, x, y, w, h)
	else
		draw_cursor_fallback(x, y, w, h)
	end
end

local function draw_page()
	local f = frames[#frames]
	if f then
		D.image(f :: any, 0, 0, D.width(), D.height())
	else
		D.rect(0, 0, D.width(), D.height(), { 11, 11, 12, 1 })
	end
	draw_native_cursor()
end

local function render(dt: number)
	local e = handset()
	if not e then
		-- The handset can take a moment to reach the hand after the tile is pressed.
		if not rt.id and vise.time.clock() - opened_at < 1.5 then return end
		error("the phone is not in the player's hand")
	end
	if rt.entity and rt.entity ~= e then error("the phone changed") end
	local now_clock = vise.time.clock()
	local tick_gap = if last_tick_at > 0 then now_clock - last_tick_at else 0
	if tick_gap > 0.5 then tick_gap = 0 end -- first tick after a pause: no throttle
	last_tick_at = now_clock
	local pending = pending_frame
	if pending then
		local slow = last_decode_tick and tick_gap > BUDGET_SLOW_TICK
		if slow then
			last_decode_tick = false -- keep pending_frame: newest frame wins on the next tick
			if now_clock - last_budget_log > 10 then
				last_budget_log = now_clock
				log(string.format("frame budget: tick gap %.0f ms, decoding web frames every other tick", tick_gap * 1000))
			end
		else
			pending_frame = nil
			on_frame(pending.path, pending.seq)
			last_decode_tick = true
		end
	end
	if native_input_mode then cursor_image() end -- load the pointer picture outside the render pass
	if not rt.id then
		local id = call("GRAPHICS::_ALLOCATE_RENDER_TARGET", "i32,i32,i32,b->i32", W, H, RT_FORMAT, false)
		if type(id) ~= "number" or id <= 0 then error("no render target") end
		rt.id, rt.entity = id, e
	end
	if rt.draws >= WARM_DRAWS then
		if not rt.attached then
			local orig = screen_of(e)
			if type(orig) ~= "number" or orig <= 0 or orig == rt.id then error("the phone has no screen to swap") end
			rt.original, rt.attached = orig, true
			set_screen(e, rt.id)
		else
			local now = screen_of(e)
			if now == rt.id then
				rt.confirmed = true
			elseif rt.confirmed then
				error("the game took the phone's screen back")
			end
		end
	end
	local default = call("HUD::GET_DEFAULT_SCRIPT_RENDERTARGET_RENDER_ID", "->i32")
	D.begin_frame(dt)
	if D.backend() ~= "game" then
		D.end_frame()
		error("VISE's game drawing is not available")
	end
	local ow, oh = D.width(), D.height()
	D.set_screen(W, H)
	call("HUD::SET_TEXT_RENDER_ID", "i32->", rt.id)
	local ok, err = pcall(draw_page)
	call("HUD::SET_TEXT_RENDER_ID", "i32->", default)
	D.set_screen(ow, oh)
	D.end_frame()
	if not ok then error(err) end
	rt.draws += 1
	-- Lets the Host pace captures to the game's actual render cadence (one request per
	-- drawn phone frame). Frames coalesce if the Host is slower; Host stops capturing
	-- when the phone is not being drawn.
	to_host({ t = "tick" })
end

-- ---- opening and closing --------------------------------------------------------------
local function close(reason: string)
	native_input_mode = false
	native_cursor.inside = false
	native_cursor.buttons = 0
	pending_frame = nil
	if not open_app then return end
	log("closed " .. open_app .. " (" .. reason .. ")")
	to_host({ t = "close" })
	open_app = nil
	closing = true
	close_started_at = vise.time.clock()
	block_until = vise.time.clock() + BLOCK_AFTER
	for id, c in calls do calls[id] = nil end
	queued = {}
end

local function open(id: string)
	if open_app == id then return end
	if open_app then close("another app") end
	if not host_ok then
		-- The host is stopped or failed to start. Ask the plugin to clear its start_failed flag
		-- and relaunch it; the "apps" reply below opens the tile the player just chose.
		pending_open, pending_open_at = id, vise.time.clock()
		to_host({ t = "retry" })
		to_host({ t = "hello" })
		log("web host unavailable; restarting")
		pcall(vise.gameui.notice, "tip", "phone-kit", "Restarting the web host...", nil, 3)
		return
	end
	pending_open = nil
	native_input_mode = false
	native_cursor.inside = false
	native_cursor.buttons = 0
	open_app, newest_seq, closing, opened_at = id, 0, false, vise.time.clock()
	pending_frame = nil
	to_host({ t = "open", app = id })
	log("opened " .. id)
end

-- ---- game calls -----------------------------------------------------------------------
local BANK, WALLET = 0x545AA73A, 0x96F2DE61 -- PATHSET_PLAYER_CURRENCY_BANK / _CURRENCY (VISE cookbook)

local function money(bucket: number, delta: number): number?
	local ok, v = pcall(call, "VISE::_ADD_CASH", "u32,i64->i64", bucket, delta)
	if ok and type(v) == "number" and v >= 0 then return v end
	return nil
end

local builtin = {}
builtin["money.get"] = function()
	local wallet, bank = money(WALLET, 0), money(BANK, 0)
	if wallet == nil or bank == nil then error("money is not available") end
	return { wallet = wallet, bank = bank }
end
-- Moves money between wallet and bank (positive: wallet to bank). Never creates money.
builtin["money.move"] = function(amount)
	if type(amount) ~= "number" or amount ~= amount or amount % 1 ~= 0 or amount == 0 or math.abs(amount) > 1e9 then
		error("amount must be a whole number")
	end
	local from, to = WALLET, BANK
	if amount < 0 then from, to, amount = BANK, WALLET, -amount end
	local have = money(from, 0)
	if have == nil then error("money is not available") end
	if have < amount then error("not enough money") end
	local left = money(from, -amount)
	if left ~= have - amount then error("the game refused the change") end
	if money(to, amount) == nil then
		money(from, amount) -- put it back
		error("the game refused the change")
	end
	return builtin["money.get"]()
end
builtin["clock"] = function()
	return {
		hour = call("CLOCK::GET_CLOCK_HOURS", "->i32"),
		minute = call("CLOCK::GET_CLOCK_MINUTES", "->i32"),
	}
end
builtin["notify"] = function(text)
	local ok, err = vise.gameui.notice("tip", apps[open_app or ""] and apps[open_app or ""].label or "phone-kit", tostring(text), nil, 5)
	if type(ok) ~= "number" then error(tostring(err)) end
	return true
end
builtin["phone.version"] = function() return VERSION end

local function run_queued()
	if #queued == 0 then return end
	local list = queued
	queued = {}
	for _, c in list do
		local ok, v = pcall(builtin[c.fn], table.unpack(c.args))
		if not ok then
			v = (tostring(v):gsub("^.-:%d+: ", ""))
			log(c.fn .. " failed: " .. v)
		end
		to_host({ t = "reply", id = c.id, ok = ok, v = v })
	end
end

local function on_call(msg)
	local id, fn = msg.id, msg.fn
	if type(id) ~= "number" or type(fn) ~= "string" or msg.app ~= open_app then return end
	if builtin[fn] then
		-- Event handlers run outside the script tick, where game natives can't be called: run it there.
		table.insert(queued, { id = id, fn = fn, args = if type(msg.args) == "table" then msg.args else {} })
	else
		calls[id] = { app = open_app, at = vise.time.clock() }
		vise.events.emit("phone_kit.call", { id = id, app = msg.app, fn = fn, args = msg.args })
	end
end

-- ---- tiles ----------------------------------------------------------------------------
local function register(list)
	for _, a in list do
		if type(a.id) == "string" and not apps[a.id] then
			local count = 0
			for _ in apps do count += 1 end
			if count >= MAX_TILES then
				log("no room for " .. a.id .. " (VISE adds at most " .. MAX_TILES .. " tiles)")
				continue
			end
			local icon_key = nil
			if type(a.icon) == "string" then
				local ok, key = pcall(vise.gameui.picture_load, a.icon, "pk_icon_" .. a.id)
				if ok and type(key) == "string" then icon_key = key end
			end
			local tile, err = phone.app_add("pk_" .. a.id, tostring(a.label), icon_key)
			if type(tile) ~= "number" then
				log("tile for " .. a.id .. " refused: " .. tostring(err))
				if icon_key then release(icon_key) end
				continue
			end
			apps[a.id] = { label = tostring(a.label), tile = tile, icon_key = icon_key }
			tile_app[tile] = a.id
			log("app " .. a.id .. " on the home screen")
		end
	end
end

-- ---- events from the host and other scripts --------------------------------------------
vise.events.on("phone_kit.host", function(msg)
	if type(msg) ~= "table" then return end
	local t = msg.t
	if t == "frame" and type(msg.path) == "string" and type(msg.seq) == "number" then
		if open_app and msg.seq > newest_seq then
			newest_seq = msg.seq
			pending_frame = { path = msg.path, seq = msg.seq }
		end
	elseif t == "apps" and type(msg.list) == "table" then
		host_ok = true
		register(msg.list)
		if pending_open then
			local want = pending_open
			pending_open = nil
			open(want)
		end
	elseif t == "native_mode" then
		native_input_mode = msg.active == true
		if not native_input_mode then native_cursor.inside = false; native_cursor.buttons = 0 end
		log("native mode " .. (if native_input_mode then "enabled" else "disabled") .. "; armed=" .. tostring(msg.armed))
	elseif t == "native_cursor" then
		if native_input_mode then
			native_cursor.inside = msg.inside == true
			native_cursor.x = if type(msg.x) == "number" then msg.x else native_cursor.x
			native_cursor.y = if type(msg.y) == "number" then msg.y else native_cursor.y
			native_cursor.buttons = if type(msg.buttons) == "number" then msg.buttons else 0
			native_cursor.seq = if type(msg.seq) == "number" then msg.seq else native_cursor.seq
		end
	elseif t == "native_status" then
		log("native status: " .. tostring(msg.event) .. " (" .. tostring(msg.detail) .. ")")
		if msg.event == "pipe_disconnected" then
			native_input_mode = false
		end
	elseif t == "native_error" then
		log("native input error at " .. tostring(msg.where) .. " code=" .. tostring(msg.code))
		pcall(vise.gameui.notice, "error", "phone-kit", "Native keyboard/mouse capture could not start. Check phone_kit_host.log and ViceHook.log.", nil, 6)
	elseif t == "native_return" then
		close("native return request")
	elseif t == "return_home" then
		if not native_input_mode then
			log("ordinary-mode Back key received; returning to phone home")
			close("keyboard Back/Esc: return to phone home")
		end
	elseif t == "call" then
		on_call(msg)
	elseif t == "exit" then
		if msg.why then
			log("app " .. tostring(msg.app) .. " could not open: " .. tostring(msg.why))
			pcall(vise.gameui.notice, "error", "phone-kit",
				"RealWeb could not open (" .. tostring(msg.why) .. "). Returned to phone home; see phone_kit_host.log.", nil, 5)
		end
		close("left the app")
	elseif t == "emit" then
		if msg.name == "cursor_size" and (msg.app == nil or msg.app == open_app) then
			local scale = if msg.v == 1 then 1 else 2
			if scale ~= cursor_scale then
				cursor_scale = scale
				log("cursor size " .. (if cursor_scale == 1 then "1X (half)" else "2X (default)"))
			end
		end
		vise.events.emit("phone_kit.app", { app = msg.app, name = msg.name, v = msg.v })
	elseif t == "gone" then
		local was_open = open_app ~= nil
		local was_retrying = pending_open ~= nil
		host_ok = false
		pending_open = nil
		close("the web host stopped")
		log("the web host stopped; see phone_kit_host.log")
		if was_open or was_retrying then
			pcall(vise.gameui.notice, "error", "phone-kit", "The web host stopped. Returned to phone home. See phone_kit_host.log.", nil, 5)
		end
	end
end)

vise.events.on("phone_kit.reply", function(msg)
	if type(msg) ~= "table" or type(msg.id) ~= "number" or not calls[msg.id] then return end
	calls[msg.id] = nil
	to_host({ t = "reply", id = msg.id, ok = msg.ok == true, v = msg.v })
end)

vise.events.on("phone_kit.to_page", function(msg)
	if open_app and type(msg) == "table" and type(msg.name) == "string" then
		to_host({ t = "event", name = msg.name, v = msg.v })
	end
end)

-- ---- the tick -------------------------------------------------------------------------
local function tick(dt: number)
	retry_releases()
	if pending_open and vise.time.clock() - pending_open_at > 5.0 then
		pending_open = nil
		log("web host restart timed out")
		pcall(vise.gameui.notice, "error", "phone-kit", "The web host could not restart. See phone_kit_host.log.", nil, 5)
	end
	if hello_at < 0 or (next(apps) == nil and host_ok and vise.time.clock() - hello_at > 10) then
		hello_at = vise.time.clock()
		to_host({ t = "hello" })
	end
	if not N.available() then
		if open_app then close("game not available") end
		return
	end
	local polled = {}
	for tile, id in tile_app do
		local n = phone.app_poll(tile) -- always read, so a press while closing is not kept for later
		if type(n) == "number" and n > 0 then polled[id] = true end
	end
	if closing or vise.time.clock() < block_until then
		for _, c in BLOCK do call("PAD::DISABLE_CONTROL_ACTION", "i32,u32,b->", 0, c, false) end
	end
	if closing then
		local done = give_back()
		if not done and close_started_at > 0 and vise.time.clock() - close_started_at > 2.0 then
			-- The game never reported the phone's own screen back (e.g. the phone was put away and
			-- re-taken while closing). Stop waiting, so the blocked controls are released.
			log("screen hand-back timed out; releasing anyway")
			if rt.id then pcall(call, "GRAPHICS::_DEALLOCATE_RENDER_TARGET", "i32->", rt.id) end
			rt = { id = nil, entity = nil, original = nil, attached = false, confirmed = false, draws = 0, restoring = false }
			done = true
		end
		if done then
			closing = false
			drop_frames() -- only now: the game may have been drawing the last one until the screen went back
		end
		return
	end
	if phone.is_open() then
		for id in polled do open(id) break end
	end
	if not open_app then return end
	if newest_seq == 0 and vise.time.clock() - opened_at > 10.0 then
		log("app " .. open_app .. " opened but the web host produced no frame")
		pcall(vise.gameui.notice, "error", "phone-kit", "The web host did not respond. Returned to phone home.", nil, 5)
		close("web host frame timeout")
		return
	end
	-- Native takeover owns all browser input; suppress legacy phone controls while active.
	if native_input_mode then
		run_queued()
		render(dt)
		return
	end
	-- Ordinary-mode R asks the Host to return to RealWeb's own home page first, and
	-- to phone home only when already there.
	local r_ok, r_pressed = pcall(vise.input.key_just_pressed, "R")
	if r_ok and r_pressed then to_host({ t = "return_app_home" }); return end
	if not phone.is_open() then
		close("phone put away")
		return
	end
	for _, c in BLOCK do call("PAD::DISABLE_CONTROL_ACTION", "i32,u32,b->", 0, c, false) end
	run_queued()
	local now = vise.time.clock()
	for id, c in calls do
		if now - c.at > CALL_TIMEOUT then
			calls[id] = nil
			to_host({ t = "reply", id = id, ok = false, v = "no script answered" })
		end
	end
	render(dt)
end

local last_error = nil
vise.on_tick(function(dt)
	local ok, err = pcall(tick, dt or 1 / 30)
	if not ok then
		if open_app then
			close("error: " .. tostring(err))
		elseif err ~= last_error then
			log(tostring(err))
		end
		last_error = err
	end
end)

vise.on_unload(function(reason)
	if open_app then close("unloading") end
	pcall(give_back)
	drop_frames()
	retry_releases()
	if reason ~= "shutdown" then
		for tile in tile_app do pcall(phone.app_remove, tile) end
		for _, a in apps do
			if a.icon_key then pcall(vise.gameui.picture_release, a.icon_key) end
		end
	end
end)

log(VERSION .. " loaded")
