local sessions = require("@account/sessions")

local M = {}

type Job = {
	build: () -> { [string]: any }?,
	run: (patch: { [string]: any }) -> any,
	success: (reply: any) -> (),
	failure: ((err: any) -> string?)?,
	skip: (() -> ())?,
	current: (() -> boolean)?,
}

local queues: { [string]: any } = {}
local epochs: { [string]: number } = {}

function M.canonical_device(device: string?): string
	if device == nil or device == "" then
		return ""
	end
	local now = sessions.now:peek()
	local home = now.here
	if home == nil then
		for _, d in now.devices or {} do
			if d.here then
				home = d.id
				break
			end
		end
	end
	return if device == home then "" else device
end

local function key_of(harness: string, device: string?): string
	return `{harness}|{M.canonical_device(device)}`
end

local function queue_for(harness: string, device: string?): any
	local key = key_of(harness, device)
	local q = queues[key]
	if not q then
		q = { running = false, waiting = {}, after = {} }
		queues[key] = q
	end
	return q
end

function M.epoch(harness: string, device: string?): number
	return epochs[key_of(harness, device)] or 0
end

function M.running(harness: string, device: string?): boolean
	local q = queue_for(harness, device)
	return q.running == true or #q.waiting > 0
end

function M.after_empty(harness: string, device: string?, fn: () -> ())
	local q = queue_for(harness, device)
	table.insert(q.after, fn)
end

local function empty(harness: string, device: string?, q: any)
	q.running = false
	if #q.waiting > 0 then
		M.run(harness, device, q)
		return
	end
	local after = q.after
	q.after = {}
	for _, fn in after do
		fn()
	end
end

function M.run(harness: string, device: string?, q: any)
	while true do
		local job: Job? = table.remove(q.waiting, 1)
		if not job then
			empty(harness, device, q)
			return
		end
		if job.current and not job.current() then
			continue
		end
		local patch = job.build()
		if not patch then
			if job.skip then
				job.skip()
			end
			continue
		end
		q.running = true
		job.run(patch):after(function(v: any)
			local current = not job.current or job.current()
			if current then
				if type(v) == "table" and v.ok == true and type(v.view) == "table" then
					local key = key_of(harness, device)
					epochs[key] = (epochs[key] or 0) + 1
				end
				job.success(v)
			end
			q.running = false
			M.run(harness, device, q)
		end, function(err: any)
			local current = not job.current or job.current()
			local action: string? = nil
			if current and job.failure then
				action = job.failure(err)
			end
			if action == "stop" then
				q.waiting = {}
			end
			q.running = false
			M.run(harness, device, q)
		end)
		return
	end
end

function M.save(harness: string, device: string?, job: Job)
	local q = queue_for(harness, device)
	table.insert(q.waiting, job)
	if not q.running then
		M.run(harness, device, q)
	end
end

function M.targeted(params: { [string]: any }, device: string?): { [string]: any }
	local target = M.canonical_device(device)
	if target ~= "" then
		params.targetDeviceId = target
	end
	return params
end

return M
