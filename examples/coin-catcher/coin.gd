extends Area2D

@export var value := 1
var spin_speed := 3.0

func _process(delta):
	rotation += spin_speed * delta

func _on_body_entered(body):
	if body.is_in_group("players"):
		body.collect(self)
		queue_free()
