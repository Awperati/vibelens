extends Node2D

const COIN = preload("res://coin.tscn")
const MOST_COINS = 12

@onready var score_text = $Score
var seconds_left := 60

func _ready():
	$Player.coins_changed.connect(_on_coins_changed)
	$Player.died.connect(_on_player_died)
	$SecondTimer.timeout.connect(_on_second_passed)
	for i in range(5):
		add_coin()

func add_coin():
	if get_tree().get_nodes_in_group("coins").size() >= MOST_COINS:
		return
	var coin = COIN.instantiate()
	coin.position = Vector2(randi_range(40, 1100), randi_range(80, 500))
	if randf() < 0.1:
		coin.value = 5
	add_child(coin)

func _on_coins_changed(amount):
	score_text.text = "Coins: " + str(amount)

func _on_second_passed():
	seconds_left -= 1
	add_coin()
	if seconds_left <= 0:
		get_tree().change_scene_to_file("res://results.tscn")

func _on_player_died():
	get_tree().reload_current_scene()
