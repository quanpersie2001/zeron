local root = require("./chat_fixture")
ui.command { id = "model.locale.zh", title = "Chinese", run = function() ui.locale:set("zh-Hans") end }
ui.command { id = "model.locale.en", title = "English", run = function() ui.locale:set("en") end }
return root
