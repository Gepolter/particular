-- Copy the bind into your Lua config; choose an unused shortcut.
hl.bind("SUPER + SHIFT + P", hl.dsp.exec_cmd("particular widget toggle"))

-- Optional glass effect on the controller, scoped to this namespace.
hl.layer_rule({ name = "particular-panel-blur", match = { namespace = "^particular-panel$" }, blur = true })
