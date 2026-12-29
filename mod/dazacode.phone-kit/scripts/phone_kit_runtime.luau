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

local VERSION = "0.3.1"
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

local function draw_page()
	local f = frames[#frames]
	if f then
		D.image(f :: any, 0, 0, D.width(), D.height())
	else
		D.rect(0, 0, D.width(), D.height(), { 11, 11, 12, 1 })
	end
end

local function render(dt: number)
	local e = handset()
	if not e then
		-- The handset can take a moment to reach the hand after the tile is pressed.
		if not rt.id and vise.time.clock() - opened_at < 1.5 then return end
		error("the phone is not in the player's hand")
	end
	if rt.entity and rt.entity ~= e then error("the phone changed") end
	local pending = pending_frame
	if pending then
		pending_frame = nil
		on_frame(pending.path, pending.seq)
	end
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
		log("native mode " .. (if native_input_mode then "enabled" else "disabled") .. "; armed=" .. tostring(msg.armed))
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
	-- R returns RealWeb to the in-game phone home screen.
	local r_ok, r_pressed = pcall(vise.input.key_just_pressed, "R")
	if r_ok and r_pressed then close("keyboard R: return to phone home"); return end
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
