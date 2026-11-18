local h = require("helpers")

local function setup(text)
	local dir = h.dir()
	local bin = vim.fs.joinpath(dir, "bin")
	vim.fn.mkdir(bin, "p")
	vim.fn.writefile({
		"#!/bin/sh",
		"printf '%s\\n' " .. vim.fn.shellescape(text),
		"sleep 100",
	}, bin .. "/pi")
	vim.fn.setfperm(bin .. "/pi", "rwxr-xr-x")

	for _, root in ipairs({ "launch", "review", "unrelated" }) do
		vim.fn.mkdir(dir .. "/" .. root .. "/src", "p")
		vim.fn.writefile({ "1", "2", "3", "4", "5", "6" },
			dir .. "/" .. root .. "/src/check.rs")
	end

	local nvim = h.spawn()
	h.remote(nvim, [[
		local dir, text = ...
		_G.queries, _G.offered, _G.messages = {}, nil, {}
		vim.notify = function(msg) table.insert(_G.messages, msg) end
		vim.ui.select = function(items) _G.offered = items end
		_G.start = function(name, symbols)
			local root = dir .. "/" .. name
			vim.lsp.start({
				name = name,
				root_dir = root,
				cmd = function()
					local closing, id = false, 0
					return {
						request = function(method, params, callback)
							id = id + 1
							local result
							if method == "initialize" then
								result = { capabilities = { workspaceSymbolProvider = true } }
							elseif method == "workspace/symbol" then
								table.insert(_G.queries, name)
								result = {}
								for _, s in ipairs(symbols) do
									local pos = { line = s.line - 1, character = 0 }
									table.insert(result, {
										name = s.name, kind = 12,
										location = {
											uri = vim.uri_from_fname(root .. "/src/check.rs"),
											range = { start = pos, ["end"] = pos },
										},
									})
								end
							end
							vim.schedule(function() callback(nil, result) end)
							return true, id
						end,
						notify = function() return true end,
						is_closing = function() return closing end,
						terminate = function() closing = true end,
					}
				end,
			}, { attach = false })
			vim.wait(1000, function()
				return #vim.lsp.get_clients({ name = name }) > 0
			end)
		end

		vim.cmd.cd(dir .. "/review")
		vim.cmd.edit(dir .. "/review/src/check.rs")
		_G.code = vim.api.nvim_get_current_win()
		vim.cmd("rightbelow vsplit | enew")
		vim.fn.jobstart("pi", { term = true, cwd = dir .. "/launch", width = 300 })
		vim.wait(3000, function()
			return vim.api.nvim_buf_get_lines(0, 0, 1, false)[1] == text
		end, 20)
		vim.cmd.stopinsert()
		_G.terminal = vim.api.nvim_get_current_win()
		vim.api.nvim_win_set_cursor(0, { 1, text:find("check", 1, true) and
			text:find("check", 1, true) - 1 or 0 })
	]], { dir, text })
	return nvim
end

local function start(nvim, name, symbols)
	h.remote(nvim, "_G.start(...)", { name, symbols })
end

local function normal(nvim, keys)
	h.remote(nvim, "vim.cmd.normal(...)", { keys })
end

local function expect_file(nvim, root, line)
	local expected = { h.dir() .. "/" .. root .. "/src/check.rs", line, true }
	local got
	vim.wait(3000, function()
		got = h.remote(nvim, [[
			return {
				vim.api.nvim_buf_get_name(0),
				vim.api.nvim_win_get_cursor(0)[1],
				vim.bo[vim.api.nvim_win_get_buf(_G.terminal)].buftype == "terminal",
			}
		]])
		return vim.deep_equal(expected, got)
	end, 20)
	h.eq(expected, got)
end

h.test("gd searches the sibling editor workspace first, not unrelated clients", function()
	local nvim = setup("check")
	start(nvim, "launch", { { name = "check", line = 2 } })
	start(nvim, "review", { { name = "check", line = 4 } })
	start(nvim, "unrelated", { { name = "check", line = 6 } })
	normal(nvim, "gd")
	expect_file(nvim, "review", 4)
	h.eq({ "review" }, h.remote(nvim, "return _G.queries"))
end)

h.test("gd falls back after the editor response has no exact symbol match", function()
	local nvim = setup("check")
	start(nvim, "launch", { { name = "check", line = 2 } })
	start(nvim, "review", { { name = "checker", line = 4 } })
	normal(nvim, "gd")
	expect_file(nvim, "launch", 2)
	h.eq({ "review", "launch" }, h.remote(nvim, "return _G.queries"))
end)

h.test("gd deduplicates locations before deciding to offer a chooser", function()
	local nvim = setup("check")
	start(nvim, "review", {
		{ name = "check", line = 4 }, { name = "check", line = 4 },
	})
	normal(nvim, "gd")
	expect_file(nvim, "review", 4)
	h.eq(false, h.remote(nvim, "return _G.offered ~= nil"))
end)

h.test("gd retains distinct locations in its chooser", function()
	local nvim = setup("check")
	start(nvim, "review", {
		{ name = "check", line = 2 }, { name = "check", line = 4 },
		{ name = "check", line = 4 },
	})
	normal(nvim, "gd")
	vim.wait(1000, function()
		return h.remote(nvim, "return _G.offered ~= nil")
	end, 20)
	h.eq(2, h.remote(nvim, "return #_G.offered"))
	h.eq({ "review" }, h.remote(nvim, "return _G.queries"))
end)

h.test("gf resolves a formatted relative path from pi launch cwd", function()
	local nvim = setup("see (`./src/../src/check.rs:4`) here")
	normal(nvim, "gf")
	expect_file(nvim, "launch", 1)
end)

h.test("gF resolves a formatted relative path and line from pi launch cwd", function()
	local nvim = setup("see (`./src/../src/check.rs:4`) here")
	normal(nvim, "gF")
	expect_file(nvim, "launch", 4)
end)

h.test("gF preserves absolute paths and line numbers", function()
	local nvim = setup("see (`" .. h.dir() .. "/launch/src/check.rs:5`) here")
	normal(nvim, "gF")
	expect_file(nvim, "launch", 5)
end)

h.test("gF expands home without using editor cwd", function()
	local nvim = setup("see (`~/src/check.rs:3`) here")
	h.remote(nvim, "vim.env.HOME = ...", { h.dir() .. "/launch" })
	normal(nvim, "gF")
	expect_file(nvim, "launch", 3)
end)

h.test("gf creates a code split when only the pi terminal remains", function()
	local nvim = setup("src/check.rs")
	h.remote(nvim, "vim.api.nvim_win_close(_G.code, true)")
	normal(nvim, "gf")
	expect_file(nvim, "launch", 1)
	h.eq(2, h.remote(nvim, "return #vim.api.nvim_tabpage_list_wins(0)"))
end)

h.test("navigation mappings leave non-pi buffers and terminals unchanged", function()
	local nvim = setup("src/check.rs")
	h.remote(nvim, [[
		vim.api.nvim_set_current_win(_G.code)
		for _, key in ipairs({ "gd", "gf", "gF" }) do
			assert(vim.fn.maparg(key, "n") == "")
		end
		vim.cmd("vsplit | enew")
		vim.fn.jobstart({ "sh", "-c", "sleep 100" }, { term = true })
		for _, key in ipairs({ "gd", "gf", "gF" }) do
			assert(vim.fn.maparg(key, "n") == "")
		end
	]])
end)
