local function send_csi(seq)
  return function()
    rex.block.call("com.superlogical.terminal", "write", { data = "\27[" .. seq })
    return true
  end
end

rex.bind("cmd+h", send_csi("104;9u"))
rex.bind("cmd+j", send_csi("106;9u"))
rex.bind("cmd+k", send_csi("107;9u"))
rex.bind("cmd+l", send_csi("108;9u"))
rex.bind("shift+cmd+h", send_csi("104;10u"))
rex.bind("shift+cmd+j", send_csi("106;10u"))
rex.bind("shift+cmd+k", send_csi("107;10u"))
rex.bind("shift+cmd+l", send_csi("108;10u"))
rex.bind("cmd+[", send_csi("91;9u"))
rex.bind("cmd+]", send_csi("93;9u"))
rex.bind("ctrl+tab", send_csi("9;5u"))

rex.set("resume.trust.pi_plain", { command = { "pi", "--session", rex.match.uuid } })
