extends CharacterBody2D
class_name Player

# How fast the hero runs.
@export var speed: float = 200.0
@onready var sprite = $Sprite2D
const JUMP_FORCE = -400.0
enum State { IDLE, RUNNING, HURT }

signal died(score)

var health := 100
var coins: Array = []
var is_alive = true

func _ready():
	add_to_group("players")
	print("Ready!")
	$Timer.timeout.connect(_on_timer_timeout)

func _physics_process(delta):
	if not is_on_floor():
		velocity.y += gravity * delta
	elif Input.is_action_just_pressed("jump") and is_alive:
		velocity.y = JUMP_FORCE
	else:
		pass
	var direction = Input.get_axis("left", "right")
	velocity.x = direction * speed if direction else 0
	move_and_slide()

func take_damage(amount: int, source = null) -> int:
	health -= amount
	if health <= 0:
		is_alive = false
		emit_signal("died", coins.size())
		died.emit(3)
		queue_free()
		return 0
	for coin in coins:
		coin.value *= 2
		if coin == null: continue
	for i in range(10):
		spawn_enemy(i)
	while coins.size() > 5:
		coins.pop_back()
		break
	match state:
		State.IDLE:
			sprite.play("idle")
		_:
			sprite.stop()
	await get_tree().create_timer(1.5).timeout
	coins.append(randi_range(1, 6))
	return health
