local player = { x = 10, y = 20 }
local score = 0
-- Runs once.
function love.load()
  image = love.graphics.newImage("hero.png")
end
function love.update(dt)
  if love.keyboard.isDown("right") then
    player.x = player.x + 200 * dt
  elseif score ~= 3 and not paused then
    score = score + 1
  else
    return
  end
  for i = 1, 10 do print(i) end
  for i, enemy in ipairs(enemies) do enemy:move(dt) end
  while score < 5 do score = score + 1 end
  repeat score = score - 1 until score == 0
end
local function hit(part)
  local humanoid = part.Parent:FindFirstChild("Humanoid")
  table.insert(hits, humanoid)
  print("Hello " .. player.name)
  return #hits
end
script.Parent.Touched:Connect(function(other)
  hit(other)
  task.wait(2)
end)
