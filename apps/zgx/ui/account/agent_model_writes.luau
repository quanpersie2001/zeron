-- Settings and the picker edit the same preferences. Build each patch after
-- the previous reply, without making unrelated agents or devices wait.
local sessions = require("@account/sessions")
local store = require("@app/screens/chat/store")

local M = {}

type Job = {
	build: () -> { [string]: any }?,
	run: (patch: { [string]: any }) -> any,
	success: (reply: any) -> (),
	failure: (err: any) -> string?,
	current: (() -> boolean)?,
}
type Queue = { jobs: { Job }, after: { () -> () }, epoch: number }
local queues: { [string]: Queue } = {}

function M.canonical_device(device: string?): string
	if not device or device == "" then
		return ""
	end
	local now = sessions.now:peek()
	if now.here == nil then
		for _, d in now.devices do
			if d.here then
				return if device == d.id then "" else device
			end
		end
	end
	return if device == now.here then "" else device
end

local function queue_for(harness: string, device: string?): Queue
	local key = `{harness}|{M.canonical_device(device)}`
	if not queues[key] then
		queues[key] = { jobs = {}, after = {}, epoch = 0 }
	end
	return queues[key]
end

function M.epoch(harness: string, device: string?): number
	return queue_for(harness, device).epoch
end

function M.running(harness: string, device: string?): boolean
	return #queue_for(harness, device).jobs > 0
end

function M.after_empty(harness: string, device: string?, fn: () -> ())
	table.insert(queue_for(harness, device).after, fn)
end

local function run(q: Queue)
	while #q.jobs > 0 do
		local job = q.jobs[1]
		local function current(): boolean
			return not job.current or job.current()
		end
		local patch = if current() then job.build() else nil
		if not patch then
			table.remove(q.jobs, 1)
			continue
		end
		local function finish()
			table.remove(q.jobs, 1)
			run(q)
		end
		job.run(patch):after(function(v: any)
			if current() then
				if type(v) == "table" and v.ok == true and type(v.view) == "table" then
					q.epoch += 1
				end
				job.success(v)
			end
			finish()
		end, function(err: any)
			if current() and job.failure(err) == "stop" then
				table.clear(q.jobs)
				run(q)
			else
				finish()
			end
		end)
		return
	end
	local after = q.after
	q.after = {}
	for _, fn in after do
		fn()
	end
end

function M.save(harness: string, device: string?, job: Job)
	local q = queue_for(harness, device)
	table.insert(q.jobs, job)
	if #q.jobs == 1 then
		run(q)
	end
end

-- Reflect a saved change immediately, before the host refreshes the catalog.
function M.apply_catalog(harness: string, device: string?, field: string, changes: { [string]: boolean })
	local catalog = store.catalog:peek()
	if M.canonical_device(catalog.device) ~= M.canonical_device(device) then
		return
	end
	local models = nil
	for i, row in catalog.models do
		local on = changes[row.value]
		if row.harness == harness and on ~= nil then
			models = models or table.clone(catalog.models)
			local copy = table.clone(row) :: any
			copy[field] = if field == "hidden" and not on then nil else on
			models[i] = copy
		end
	end
	if models then
		local updated = table.clone(catalog)
		updated.models = models
		store.catalog:set(updated)
	end
end

return M
