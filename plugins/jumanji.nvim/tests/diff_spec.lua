local h = require("helpers")

-- A repo whose commit at @- changes two files, a and b.
local function two_files()
	local dir = h.repo().main
	vim.fn.writefile({ "a" }, vim.fs.joinpath(dir, "a"))
	vim.fn.writefile({ "b" }, vim.fs.joinpath(dir, "b"))
	h.jj(dir, { "commit", "-m", "two files" })
	return dir, vim.trim(h.jj(dir, { "log", "--no-graph", "-r", "@-", "-T", "commit_id" }))
end

local open = [[
	local root, commit_id, path = ...
	local file = { status = "A", source = path, path = path }
	require("jumanji.diff").open(root, { commit_id = commit_id }, file, false)
]]

local diff_wins = [[
	local out = {}
	for _, w in ipairs(vim.api.nvim_tabpage_list_wins(0)) do
		if vim.wo[w].diff then
			out[#out + 1] = vim.fn.fnamemodify(vim.api.nvim_buf_get_name(vim.api.nvim_win_get_buf(w)), ":t")
		end
	end
	return { wins = #vim.api.nvim_tabpage_list_wins(0), diff = out }
]]

h.test("a file's diff reuses the split of the previous one", function()
	local dir, commit_id = two_files()
	local nvim = h.nvim(dir)

	h.lua(nvim, open, { dir, commit_id, "a" })
	h.lua(nvim, open, { dir, commit_id, "b" })

	h.eq({ wins = 3, diff = { "b", "b" } }, h.lua(nvim, diff_wins))
end)

h.test("a file's diff opens a new split once the previous one is closed", function()
	local dir, commit_id = two_files()
	local nvim = h.nvim(dir)

	h.lua(nvim, open, { dir, commit_id, "a" })
	h.lua(nvim, "vim.cmd.close()")
	h.lua(nvim, open, { dir, commit_id, "b" })

	h.eq({ wins = 4, diff = { "b", "b" } }, h.lua(nvim, diff_wins))
end)
