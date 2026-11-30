local settings = require("bamboo.settings")
local accounts = require("bamboo.accounts")
local platform = require("bamboo.platform")
local loaders = require("bamboo.loaders")
local downloader = require("bamboo.downloader")

local options = settings.defaults()
local player = accounts.offline("Steve")

print(platform.os, platform.arch, platform.data_directory)
print(player.name, player.uuid)
print("Verify game files:", options.check_integrity)
print("Available loaders:", table.concat(loaders.available, ", "))
print("Native download function:", type(downloader.download))
