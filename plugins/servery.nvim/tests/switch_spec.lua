local h = require("helpers")
local utils = require("servery.utils")
local servery = require("servery")

local find_session = function(socket)
	return vim.iter(servery.list_sessions("active")):find(function(s) return s.server.socket == socket end)
end

h.test("switch_to keeps the current session running when detach is nil", function()
	local other = h.spawn(h.dir("other"))
	utils.switch_to(other)
	h.eq({ { server = other, bang = false } }, h.connects())
end)

h.test("switch_to keeps the current session running when detach is false", function()
	local other = h.spawn(h.dir("other"))
	utils.switch_to(other, false)
	h.eq({ { server = other, bang = false } }, h.connects())
end)

h.test("switch_to stops the current session only when detach is true", function()
	local other = h.spawn(h.dir("other"))
	utils.switch_to(other, true)
	h.eq({ { server = other, bang = true } }, h.connects())
end)

h.test("switch_to does nothing when given the current session", function()
	utils.switch_to(vim.v.servername)
	utils.switch_to(vim.v.servername, true)
	h.eq({}, h.connects())
end)

h.test("switching to a running session keeps the current one running", function()
	local other = h.spawn(h.dir("other"))
	find_session(other):switch()
	h.eq({ { server = other, bang = false } }, h.connects())
end)

h.test("switch and detach to a running session stops the current one", function()
	local other = h.spawn(h.dir("other"))
	find_session(other):switch(true)
	h.eq({ { server = other, bang = true } }, h.connects())
end)

h.test("switching to an inactive dir starts nvim there and keeps the current one running", function()
	local dir = h.dir("fresh")
	h.setup({ dirs = { dir } })

	local session = servery.list_sessions("inactive")[1]
	h.eq(dir, session.cwd)
	session:switch()

	local connects = h.connects()
	h.eq(1, #connects)
	h.eq(false, connects[1].bang)
	h.truthy(h.wait_running(connects[1].server), "new session is not running")
	h.eq(dir, h.remote(connects[1].server, "return vim.fn.getcwd()"))
end)

h.test(":S opens the picker", function()
	local opened = false
	package.loaded["servery.ui.test"] = { select = function() opened = true end }
	h.setup({ ui = { provider = "test" } })

	vim.cmd.S()

	package.loaded["servery.ui.test"] = nil
	h.truthy(opened, "the picker did not open")
end)

h.test(":Sn, :So and :Sc have long names :Snew, :Sopen and :Sclose", function()
	for _, cmd in ipairs({ "Sn", "Snew", "So", "Sopen", "Sc", "Sclose" }) do
		h.eq(2, vim.fn.exists(":" .. cmd), cmd)
	end
end)

h.test(":Sn <dir> starts a session there and keeps the current one running", function()
	local dir = h.dir("fresh")
	vim.cmd.Sn(vim.fn.fnameescape(dir))

	local connects = h.connects()
	h.eq(1, #connects)
	h.eq(false, connects[1].bang)
	h.truthy(h.wait_running(connects[1].server), "new session is not running")
	h.eq(dir, h.remote(connects[1].server, "return vim.fn.getcwd()"))
end)

h.test(":Sn <dir> starts a new session even when one is running there", function()
	local dir = h.dir("other")
	local other = h.spawn(dir)

	vim.cmd.Sn(vim.fn.fnameescape(dir))

	local connects = h.connects()
	h.eq(1, #connects)
	h.truthy(connects[1].server ~= other, "switched to the running session")
	h.truthy(h.wait_running(connects[1].server), "new session is not running")
	h.eq(dir, h.remote(connects[1].server, "return vim.fn.getcwd()"))
	h.truthy(h.is_running(other), "the running session was stopped")
end)

h.test(":Sn twice in a row starts two sessions", function()
	local dir = h.dir("fresh")

	vim.cmd.Sn(vim.fn.fnameescape(dir))
	vim.cmd.Sn(vim.fn.fnameescape(dir))

	local connects = h.connects()
	h.eq(2, #connects)
	h.truthy(connects[1].server ~= connects[2].server, "both sessions got the same socket")
	h.truthy(h.wait_running(connects[1].server), "first session is not running")
	h.truthy(h.wait_running(connects[2].server), "second session is not running")
end)

h.test(":Sn with no dir starts a session in the cwd", function()
	vim.cmd.Sn()

	local connects = h.connects()
	h.eq(1, #connects)
	h.truthy(h.wait_running(connects[1].server), "new session is not running")
	h.eq(vim.uv.fs_realpath(vim.fn.getcwd()), vim.uv.fs_realpath(h.remote(connects[1].server, "return vim.fn.getcwd()")))
end)

h.test(":Sn! <dir> starts a session there and stops the current one", function()
	local dir = h.dir("fresh")
	vim.cmd({ cmd = "Sn", args = { dir }, bang = true })

	local connects = h.connects()
	h.eq(1, #connects)
	h.eq(true, connects[1].bang)
end)

h.test(":Sn <missing dir> errors and does not switch", function()
	vim.cmd.Sn("/no/such/dir")
	h.eq({}, h.connects())
	h.eq({ "No such directory found '/no/such/dir'" }, h.notes(vim.log.levels.ERROR))
end)

h.test(":So <name> switches to the running session with that name", function()
	local other = h.spawn(h.dir("other"))
	vim.cmd.So("other")
	h.eq({ { server = other, bang = false } }, h.connects())
end)

h.test(":So <name> starts a session in the configured folder with that name", function()
	local dir = h.dir("idle")
	h.setup({ dirs = { dir } })

	vim.cmd.So(vim.fn.fnamemodify(dir, ":~"))

	local connects = h.connects()
	h.eq(1, #connects)
	h.eq(false, connects[1].bang)
	h.truthy(h.wait_running(connects[1].server), "new session is not running")
	h.eq(dir, h.remote(connects[1].server, "return vim.fn.getcwd()"))
end)

h.test(":So <unknown name> errors and does not switch", function()
	vim.cmd.So("nothing")
	h.eq({}, h.connects())
	h.eq({ "No session found named 'nothing'" }, h.notes(vim.log.levels.ERROR))
end)

h.test(":So with no name or count errors", function()
	vim.cmd.So()
	h.eq({}, h.connects())
	h.eq(1, #h.notes(vim.log.levels.ERROR))
end)

h.test(":[N]So switches to the Nth other session and keeps the current one running", function()
	local other = h.spawn(h.dir("other"))
	vim.cmd({ cmd = "So", count = 1 })
	h.eq({ { server = other, bang = false } }, h.connects())
end)
