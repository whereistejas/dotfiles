local h = require("helpers")

-- jj takes a second longer than this in every test here: whatever waits for
-- it on the main loop takes longer than this.
local SNAPPY_MS = 300

local open_log = [[
	require("jumanji").open(nil, ...)
	return vim.api.nvim_get_current_buf()
]]

local shows = [[
	local buf, pattern = ...
	for _, line in ipairs(vim.api.nvim_buf_get_lines(buf, 0, -1, false)) do
		if line:find(pattern) then return true end
	end
	return false
]]

local function snappy(ms, what)
	h.truthy(ms < SNAPPY_MS, ("%s held up nvim for %d ms"):format(what, ms))
end

-- A log of the repo, read before jj turns slow, its cursor on the commit "first".
local function slow_log()
	local dir = h.repo().main
	local nvim = h.nvim(dir)
	local buf = h.lua(nvim, open_log, { dir })
	h.wait_for(nvim, shows, { buf, "first" })
	h.lua(nvim, [[vim.fn.search("first")]])
	h.slow_jj(nvim)
	return dir, nvim, buf
end

local function commit_id(dir, rev)
	return vim.trim(h.jj(dir, { "log", "--ignore-working-copy", "--no-graph", "-r", rev, "-T", "commit_id.short(8)" }))
end

local function description(dir, rev)
	return h.jj(dir, { "log", "--ignore-working-copy", "--no-graph", "-r", rev, "-T", "description.first_line()" })
end

h.test("opening a log doesn't wait for jj", function()
	local dir = h.repo().main
	local nvim = h.nvim(dir)
	h.slow_jj(nvim)

	local ms, buf = h.timed(nvim, open_log, { dir })

	snappy(ms, "opening the log")
	h.truthy(h.wait_for(nvim, shows, { buf, "first" }), "the log never filled")
end)

h.test("a log re-reads the repo in the background", function()
	local dir, nvim, buf = slow_log()
	h.jj(dir, { "new", "-m", "later" })

	local ms = h.timed(nvim, [[require("jumanji").refresh_root(...)]], { dir })

	snappy(ms, "refreshing the log")
	h.truthy(h.wait_for(nvim, shows, { buf, "later" }), "the log never showed the new commit")
end)

h.test("expanding a commit lists its files in the background", function()
	local _, nvim, buf = slow_log()

	local ms = h.timed(nvim, [[require("jumanji").expand()]])

	snappy(ms, "expanding the commit")
	h.truthy(h.wait_for(nvim, shows, { buf, "A file$" }), "the files never showed")
end)

h.test("a file's diff fills in in the background", function()
	local dir, nvim = slow_log()

	local ms = h.timed(nvim, [[
		local root, id = ...
		require("jumanji.diff").open(root, { commit_id = id }, { status = "A", source = "file", path = "file" }, false)
	]], { dir, commit_id(dir, "@-") })

	snappy(ms, "opening the diff")
	h.truthy(h.wait_for(nvim, [[return vim.deep_equal(vim.api.nvim_buf_get_lines(0, 0, -1, false), { "x" })]]),
		"the file never filled")
end)

h.test("a commit's whole change fills in in the background", function()
	local dir, nvim = slow_log()

	local ms = h.timed(nvim, [[require("jumanji.diff").open_show(..., { commit_id = select(2, ...) })]],
		{ dir, commit_id(dir, "@-") })

	snappy(ms, "opening the change")
	h.truthy(h.wait_for(nvim, shows, { 0, "^%+x$" }), "the change never filled")
end)

h.test("a log action runs jj in the background", function()
	local dir, nvim = slow_log()

	local ms = h.timed(nvim, [[require("jumanji").edit()]])

	snappy(ms, "jj edit")
	h.truthy(vim.wait(5000, function() return description(dir, "@") == "first" end, 50), "jj edit never ran")
end)

h.test("moving a bookmark lists bookmarks in the background", function()
	local dir, nvim = slow_log()
	h.jj(dir, { "bookmark", "create", "b", "-r", "root()" })

	local ms = h.timed(nvim, [[
		vim.ui.select = function(items, _, on_choice) on_choice(items[1]) end
		require("jumanji").set_bookmark()
	]])

	snappy(ms, "moving the bookmark")
	h.truthy(vim.wait(5000, function() return description(dir, "b") == "first" end, 50), "the bookmark never moved")
end)
