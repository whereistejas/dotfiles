local h = require("helpers")

-- A colorscheme whose every standard group has a colour of its own, with
-- Comment italic as in many themes, on black text on white.
local scheme = [[
	vim.cmd("highlight clear")
	vim.api.nvim_set_hl(0, "Normal", { fg = 0x000000, bg = 0xffffff })
	local groups = { "Comment", "NonText", "Special", "Constant", "Number", "Identifier", "String",
		"Character", "Function", "Title", "Type", "Statement", "Operator", "Directory" }
	for i, name in ipairs(groups) do
		vim.api.nvim_set_hl(0, name, { fg = i * 0x0a0b0c, italic = name == "Comment" })
	end
	vim.api.nvim_exec_autocmds("ColorScheme", {})
]]

local commit_row = [[
	local out = {}
	for _, name in ipairs({ "JumanjiGraph", "JumanjiChangeIdPrefix", "JumanjiWorkspace", "JumanjiBookmark",
		"JumanjiAuthor", "JumanjiTimestamp", "JumanjiCommitId" }) do
		local hl = vim.api.nvim_get_hl(0, { name = name, link = false })
		out[name] = { fg = hl.fg, italic = hl.italic or false }
	end
	return out
]]

h.test("each part of a commit row has a colour of its own, none italic", function()
	local nvim = h.nvim(h.repo().main)
	h.lua(nvim, scheme)

	local parts = h.lua(nvim, commit_row)

	local by_fg = {}
	for name, hl in pairs(parts) do
		h.truthy(hl.fg, name .. " has no colour")
		h.eq(false, hl.italic, name .. " is italic")
		h.eq(nil, by_fg[hl.fg], name .. " has the colour of " .. tostring(by_fg[hl.fg]))
		by_fg[hl.fg] = name
	end
end)

h.test("an expanded commit's message and file paths are fainter than Normal", function()
	local dir = h.repo().main
	h.jj(dir, { "describe", "-r", "@-", "-m", "first\n\nbody" })
	local nvim = h.nvim(dir)
	h.lua(nvim, scheme)

	local buf = h.lua(nvim, [[require("jumanji").open(nil, ...) return vim.api.nvim_get_current_buf()]], { dir })
	h.wait_for(nvim, [[return vim.api.nvim_buf_line_count(...) > 3]], { buf })
	h.lua(nvim, [[vim.fn.search("first") require("jumanji").expand()]])

	local marks = h.wait_for(nvim, [[
		local out = {}
		local ns = vim.api.nvim_get_namespaces()["jumanji"]
		for _, m in ipairs(vim.api.nvim_buf_get_extmarks(..., ns, 0, -1, { details = true })) do
			local text = vim.api.nvim_buf_get_text(..., m[2], m[3], m[2], m[4].end_col, {})[1]
			out[text] = m[4].hl_group
		end
		return out["file"] and out
	]], { buf })
	h.eq("JumanjiDetail", marks["body"])
	h.eq("JumanjiDetail", marks["file"])

	local fg = h.lua(nvim, [[return vim.api.nvim_get_hl(0, { name = "JumanjiDetail", link = false }).fg]])
	local r, g, b = math.floor(fg / 0x10000), math.floor(fg / 0x100) % 0x100, fg % 0x100
	h.truthy(r == g and g == b and r > 0 and r < 0x80, ("JumanjiDetail is #%06x, not a dark grey"):format(fg))
end)
