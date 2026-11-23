local h = require("helpers")
local saved = require("servery.saved")

local complete = function(cmd) return vim.fn.getcompletion(cmd .. " ", "cmdline") end

h.test(":So <name> switches to the session saved under that name", function()
	local other = h.spawn(h.dir("other"))
	h.remote(other, [[vim.g.servery_name = "work"]])

	vim.cmd.So("work")

	h.eq({ { server = other, bang = false } }, h.connects())
end)

h.test("a saved name wins over another session's folder name", function()
	local named = h.spawn(h.dir("named"))
	h.remote(named, [[vim.g.servery_name = "other"]])
	h.spawn(h.dir("other"))

	vim.cmd.So("other")

	h.eq({ { server = named, bang = false } }, h.connects())
end)

h.test("a session with a saved name can still be found by its folder name", function()
	local other = h.spawn(h.dir("other"))
	h.remote(other, [[vim.g.servery_name = "work"]])

	vim.cmd.So("other")

	h.eq({ { server = other, bang = false } }, h.connects())
end)

h.test("a name shared by several sessions is an error and nothing is switched", function()
	local a = h.spawn(h.dir("a/git"))
	local b = h.spawn(h.dir("b/git"))

	vim.cmd.So("git")

	h.truthy(h.is_running(a) and h.is_running(b), "a session was stopped")
	h.eq({}, h.connects())
	h.eq(1, #h.notes(vim.log.levels.ERROR))
	h.truthy(h.notes(vim.log.levels.ERROR)[1]:find("ambiguous", 1, true))
end)

h.test(":So completes saved names for named sessions, folders for the rest, and closed saves", function()
	local named = h.spawn(h.dir("named"))
	h.remote(named, [[vim.g.servery_name = "work"]])
	h.spawn(h.dir("other"))
	local idle = h.dir("idle")
	h.setup({ dirs = { idle } })
	local closed = h.spawn(h.dir("closed"))
	saved.save({ name = "old", socket = closed })
	h.remote(closed, "vim.defer_fn(function() vim.cmd('qall!') end, 10)")
	h.truthy(h.wait_stopped(closed), "session did not stop")

	local names = complete("So")
	table.sort(names)
	local expected = { "old", "other", "work", vim.fn.fnamemodify(idle, ":~") }
	table.sort(expected)
	h.eq(expected, names)
end)
