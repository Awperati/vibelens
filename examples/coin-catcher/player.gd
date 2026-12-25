extends CharacterBody2D
class_name Player

# How the player moves and gets hurt.
@export var speed := 220.0
@export var jump_strength := 420.0
@onready var sprite = $Sprite

var lives := 3
var coins := 0
var safe := false

signal coins_changed(amount)
signal died

func _ready():
	add_to_group("players")
	coins_changed.emit(coins)

func _physics_process(delta):
	if not is_on_floor():
		velocity.y += 980 * delta
	elif Input.is_action_just_pressed("jump"):
		velocity.y = -jump_strength

	velocity.x = Input.get_axis("left", "right") * speed
	if velocity.x != 0:
		sprite.play("run")
	else:
		sprite.play("idle")
	move_and_slide()

func collect(coin):
	coins += coin.value
	coins_changed.emit(coins)
	if coins % 25 == 0:
		lives += 1

func take_damage():
	if safe:
		return
	lives -= 1
	if lives <= 0:
		died.emit()
		queue_free()
		return
	safe = true
	sprite.play("hurt")
	await get_tree().create_timer(1.5).timeout
	safe = false
