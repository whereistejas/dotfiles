local utils = require("servery.utils")
local Session = require("servery.session")

local M = {}

---@alias servery.ui_provider "builtin" | "snacks" | "fzf" | "telescope" | "mini_pick"
---@alias servery.action "switch" | "switch_and_detach" | "spawn" | "detach"

---Sessions saved as `name`, else those whose display name is `name`
---@param sessions servery.Session[]
---@param name string
---@return servery.Session[]
local find_by_name = function(sessions, name)
	local named = vim.tbl_filter(function(s) return s.server ~= nil and s.server.name == name end, sessions)
	if #named > 0 then
		return named
	end
	return vim.tbl_filter(function(s) return s:display_name() == name end, sessions)
end

---@param opts { count: integer?, name: string?, status: ("any" | "active" | "inactive")? }
---@return servery.Session?
---@return boolean ambiguous whether `name` matched several sessions
local get_session = function(opts)
	local sessions = M.list_sessions(opts.status)

	if opts.count then
		local servers = vim.tbl_filter(
			function(session) return session.server and session.server.socket ~= vim.v.servername or false end,
			sessions
		)
		local out = servers[opts.count]
		if not out then
			utils.notify_error(
				"Could not get last server #%d. Only found %d other servers running",
				opts.count,
				#servers
			)
		end
		return out
	end

	if opts.name then
		local found = find_by_name(sessions, opts.name)
		if #found > 1 then
			utils.notify_error(
				"Session name '%s' is ambiguous: %d sessions match",
				opts.name,
				#found
			)
			return nil, true
		end
		return found[1], false
	end

	return nil, false
end

---@param sessions servery.Session[]
---@return string[]
local complete_names = function(sessions)
	local names = vim.tbl_map(function(session) return session:name() end, sessions)
	return vim.fn.uniq(vim.fn.sort(names))
end

---Switch to the session named `name`: a running one, else a saved one, else
---a configured folder
---@param name string
local open = function(name)
	local session, ambiguous = get_session({ name = name, status = "active" })
	if ambiguous then
		return
	elseif session then
		return session:switch()
	end

	local saved = require("servery.saved")
	if vim.iter(saved.list()):any(function(s) return s.name == name end) then
		return saved.restore(name)
	end

	session, ambiguous = get_session({ name = name, status = "inactive" })
	if session then
		session:switch()
	elseif not ambiguous then
		utils.notify_error("No session found named '%s'", name)
	end
end

---@param names string[]
---@param fn fun(args: vim.api.keyset.create_user_command.command_args)
---@param opts vim.api.keyset.user_command
local create_cmd = function(names, fn, opts)
	for _, name in ipairs(names) do
		vim.api.nvim_create_user_command(name, fn, opts)
	end
end

local setup_cmds = function()
	vim.api.nvim_create_user_command("S", function() M.show_ui() end, {})

	create_cmd({ "Sn", "Snew" }, function(args)
		local dir = args.fargs[1] or vim.fn.getcwd()
		local stat = vim.uv.fs_stat(vim.fs.normalize(dir))
		if stat and stat.type == "directory" then
			utils.switch_to(spawn_nvim(dir), args.bang)
		else
			utils.notify_error("No such directory found '%s'", dir)
		end
	end, { nargs = "?", bang = true, complete = "dir" })

	create_cmd({ "So", "Sopen" }, function(args)
		local count = args.count ~= 0 and args.count or nil
		local name = args.fargs[1]

		assert(not (count and name), "Cannot combine forms `:[N]So` and `:So [name]`")

		if count then
			local session = get_session({ count = count })
			if session then
				session:switch()
			end
		elseif name then
			open(name)
		else
			utils.notify_error("Give a session name or count, e.g. `:So <name>` or `:1So`")
		end
	end, {
		nargs = "?",
		count = true,
		complete = function()
			local saved = vim.tbl_map(function(s) return s.name end, require("servery.saved").list({ closed = true }))
			return vim.fn.uniq(vim.fn.sort(vim.list_extend(complete_names(M.list_sessions()), saved)))
		end,
	})

	create_cmd({ "Sc", "Sclose" }, function(args)
		local count = args.count ~= 0 and args.count or nil
		local name = args.fargs[1]

		assert(not (count and name), "Cannot combine forms `:[N]Sc` and `:Sc [name]`")

		if count then
			local session = get_session({ count = count, status = "active" })
			if session then
				session:stop(args.bang)
			end
		elseif not name or require("servery.saved").save({ name = name }) then
			Session.new(M.cwd(), { socket = vim.v.servername }):stop(args.bang)
		end
	end, { nargs = "?", count = true, bang = true })
end

cfg_defaults = function()
	---@class servery.Cfg
	local out = {
		---@type string[] | fun(): string[]
		dirs = function() return vim.fn.glob("~/*", true, true) end,
		---@type fun(): string[]
		servers = function()
			return vim.tbl_filter(
				-- By default, servers are only shown if the 'name' part of the
				-- server name is "nvim". See `:h serverstart()` for more info.
				function(s) return vim.startswith(vim.fs.basename(s), "nvim.") end,
				vim.fn.serverlist({ peer = true })
			)
		end,
		session_dir = vim.fs.normalize(vim.fs.joinpath(vim.fn.stdpath("run") --[[@as string]], "..", "servery")),
		saved_dir = vim.fs.joinpath(vim.fn.stdpath("state") --[[@as string]], "servery", "saved"),
		---@type string[]
		spawn_cmd = { vim.v.progpath },
		ui = {
			provider = "builtin", ---@type servery.ui_provider
			prompt = "Switch Nvim Session",
			icons = {
				current = "",
				active = "",
				inactive = "",
			},
			---@type table<string, servery.action>
			actions = {
				["<enter>"] = "switch",
				["<c-g>"] = "switch_and_detach",
				["<c-x>"] = "detach",
				["<c-s>"] = "spawn",
			},
			---@type table<string, servery.action>
			fzf_actions = {
				["enter"] = "switch",
				["ctrl-g"] = "switch_and_detach",
				["ctrl-x"] = "detach",
				["ctrl-s"] = "spawn",
			},
		},
	}

	return out
end

---@type table<string, vim.api.keyset.highlight>
local highlights = {
	ServeryLineCurrent = { link = "@keyword" },
	ServeryLineActive = { link = "NONE" },
	ServeryLineInactive = { link = "NONE" },
	ServeryIconCurrent = { link = "CursorLineNr" },
	ServeryIconActive = { link = "@label" },
	ServeryIconInactive = { link = "ComplHint" },
	ServeryTime = { link = "Comment" },
	ServeryTitle = { link = "Comment" },
}

local set_highlights = function()
	for group, hl in pairs(highlights) do
		hl.default = true
		vim.api.nvim_set_hl(0, group, hl)
	end
end

M.cfg = nil --[[@as servery.Cfg?]]

---@param opts? servery.Cfg | {}
M.setup = function(opts)
	if not M.cfg then
		M.cfg = vim.tbl_deep_extend("force", cfg_defaults(), opts or {})
		vim.g.servery_original_cwd = vim.fn.getcwd()

		set_highlights()
		vim.api.nvim_create_autocmd("ColorScheme", { callback = set_highlights })

		require("servery.utils").mkdir(M.cfg.session_dir)
		setup_cmds()
	end
end

---@return servery.Cfg
M.get_cfg = function()
	assert(M.cfg, "Config is empty. Please call servery.setup()")
	return M.cfg
end

---@class servery.ServerInfo
---@field socket string
---@field pid integer
---@field original_cwd string?
---@field title string?
---@field useractive integer?
---@field starttime integer?
---@field name string?
---@field pi servery.Pi[]

---A neovim session may move to a different cwd, e.g. using :cd. servery.nvim
---keeps a record of where the session originally started, e.g. session name
---doesn't change too much in the UI.
---
---Currently gets cleared on :restart unless `globals` appears in
---'sessionoptions'.
---
---@return string
M.cwd = function() return vim.g.servery_original_cwd or vim.fn.getcwd() end

-- Runs in each server to work out its title; see Session:title()
local title_code = [[
	local name = vim.g.servery_name
	if type(name) == "string" and name ~= "" then
		return name
	end

	local is_float = function(win) return vim.api.nvim_win_get_config(win).relative ~= "" end
	local term_title = function(win)
		local buf = vim.api.nvim_win_get_buf(win)
		local title = vim.bo[buf].buftype == "terminal" and vim.b[buf].term_title
		if type(title) == "string" and title ~= "" and not vim.startswith(title, "term://") then
			return title
		end
	end

	-- The picker itself may be focused, so look past floating windows
	local wins = vim.tbl_filter(function(w) return not is_float(w) end, vim.api.nvim_tabpage_list_wins(0))
	local cur = vim.api.nvim_get_current_win()
	if is_float(cur) then
		local prev = vim.fn.win_getid(vim.fn.winnr("#"))
		cur = prev ~= 0 and not is_float(prev) and prev or wins[1]
	end
	if not cur then
		return nil
	end

	local title = term_title(cur)
	if title then
		return title
	end
	for _, win in ipairs(wins) do
		title = term_title(win)
		if title then
			return title
		end
	end

	for _, win in ipairs({ cur, unpack(wins) }) do
		local buf = vim.api.nvim_win_get_buf(win)
		local file = vim.api.nvim_buf_get_name(buf)
		if vim.bo[buf].buftype == "" and file ~= "" then
			return vim.fn.fnamemodify(file, ":~:.")
		end
	end
]]

---@return servery.SessionActive
local get_server_info = function(server)
	local chan = vim.fn.sockconnect("pipe", server, { rpc = true })
	assert(chan ~= 0, "Could not connect to server at " .. server)

	local out = Session.new(vim.rpcrequest(chan, "nvim_call_function", "getcwd", {})--[[@as string]], {
		socket = server,
		pid = vim.rpcrequest(chan, "nvim_call_function", "getpid", {}) --[[@as integer]],
		useractive = vim.fn.has("nvim-0.13") == 1 and vim.rpcrequest(chan, "nvim_get_vvar", "useractive") or nil --[[@as integer?]],
		starttime = vim.fn.has("nvim-0.13") == 1 and vim.rpcrequest(chan, "nvim_get_vvar", "starttime") or nil --[[@as integer?]],
		original_cwd = utils.nilify(vim.rpcrequest(
			chan,
			"nvim_exec_lua",
			[[
				local ok, cwd = pcall(function() require("servery").cwd() end)
				return ok and cwd or nil
			]],
			{}
		)) --[[@as string?]],
	})
	local title = vim.rpcrequest(chan, "nvim_exec_lua", title_code, {})
	out.server.title = type(title) == "string" and title or nil
	local info = vim.rpcrequest(chan, "nvim_exec_lua", require("servery.pi").remote_code, {})
	out.server.name = info.name
	out.server.pi = info.pi
	vim.fn.chanclose(chan)
	return out
end

---List running servers
---
---@return servery.SessionActive[]
list_servers = function()
	local out = {}
	for _, server in ipairs(M.get_cfg().servers()) do
		if not vim.tbl_contains(out, server) then
			table.insert(out, server)
		end
	end

	-- Servers already started by servery should always be included
	for name, type in vim.fs.dir(M.get_cfg().session_dir) do
		if type == "socket" then
			local server = vim.fs.joinpath(M.get_cfg().session_dir, name)
			if not vim.tbl_contains(out, server) then
				table.insert(out, server)
			end
		end
	end

	-- A server killed without cleaning up leaves its socket behind.
	return vim.iter(out)
		:map(function(server)
			local ok, info = pcall(get_server_info, server)
			return ok and info or nil
		end)
		:totable()
end

---List configured session directories
---
---@return servery.Session[]
list_dirs = function()
	local cfg = M.get_cfg()
	local dirs = type(cfg.dirs) == "table" and cfg.dirs or cfg.dirs()
	return vim.tbl_map(Session.new, dirs)
end

---List the sessions discoverable by servery
---
---@param status? "any" | "active" | "inactive"
---@return servery.Session[]
M.list_sessions = function(status)
	status = status or "any"
	local out = {} --[[@as servery.Session[] ]]

	if status == "any" or status == "active" then
		vim.list_extend(out, list_servers())
	end

	if status == "any" or status == "inactive" then
		vim.list_extend(out, list_dirs())
	end

	table.sort(out, function(a, b)
		if a.server and not b.server then
			return true
		end

		if b.server and not a.server then
			return false
		end

		if a.server and b.server then
			if vim.fs.normalize(a.server.socket) == vim.v.servername then
				return true
			end

			if vim.fs.normalize(b.server.socket) == vim.v.servername then
				return false
			end

			local sort_by = vim.fn.has("nvim-0.13") == 1 and "useractive" or "pid"

			return a.server[sort_by] > b.server[sort_by]
		end

		return a.cwd < b.cwd
	end)

	return out
end

---@param provider? servery.ui_provider
M.show_ui = function(provider)
	provider = provider or M.get_cfg().ui.provider
	require("servery.ui." .. provider).select()
end

-- Several sessions can start in the same dir within a second
local spawn_count = 0

---@param dir string
---@param extra_args? string[]
---@return string
spawn_nvim = function(dir, extra_args)
	dir = vim.fs.normalize(dir)
	local stat = vim.uv.fs_stat(dir)
	assert(stat and stat.type == "directory", string.format("`%s` is not a directory", dir))

	spawn_count = spawn_count + 1
	local server_name = string.format(
		"%s-%s-%d-%d.pipe",
		vim.fs.basename(dir):sub(1, 5),
		os.date("%Y%m%d-%H%M%S"),
		vim.fn.getpid(),
		spawn_count
	)
	local server_file = vim.fs.joinpath(M.get_cfg().session_dir, server_name)
	local cmd = vim.list_extend(vim.deepcopy(M.get_cfg().spawn_cmd), { "--headless", "--listen", server_file })
	vim.list_extend(cmd, extra_args or {})
	local cmd_str = table.concat(cmd, " ")

	local chan = vim.fn.jobstart(cmd, { detach = true, cwd = dir })

	if chan == 0 or chan == -1 then
		error(string.format("Failed to spawn nvim with command `%s`", cmd_str))
	end

	return server_file
end

---@param opts { dir: string?, server: string? }
---@param detach boolean?
connect = function(opts, detach)
	assert(opts.dir or opts.server, "Must supply `dir` or `server`")
	utils.switch_to(opts.server or spawn_nvim(opts.dir), detach)
end

return M
