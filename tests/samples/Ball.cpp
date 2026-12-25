#include <iostream>
#include "Ball.h"
#define MAX_BALLS 10
class Ball : public Actor {
public:
    float speed = 3.0f;
    Ball(int x) : x_(x) { reset(); }
    void Tick(float DeltaTime) {
        position.x += speed * DeltaTime;
        if (position.x > 100 || !visible) { speed = -speed; }
        else { bounce(); }
    }
private:
    int x_;
};
int Ball::hits(const std::string& name) {
    int total = 0;
    for (int i = 0; i < MAX_BALLS; ++i) { total += i; }
    for (auto& b : balls) { b->Draw(); }
    std::cout << "Total: " << total << std::endl;
    int* p = nullptr;
    delete p;
    Ball* ball = new Ball(3);
    switch (total) { case 1: go(); break; default: stop(); }
    do { total--; } while (total > 0);
    return total;
}
int main() { Ball b(2); return 0; }
