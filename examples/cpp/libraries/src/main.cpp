#include <iostream>

#include <greet/greet.h>
#include <shapes/shapes.h>
#include <units/units.h>

int main() {
    std::cout << greet::hello("cuno") << "\n";
    std::cout << "area: " << shapes::area(3, 4) << "\n";
    std::cout << "2 m = " << units::to_cm(2) << " cm\n";
    return 0;
}
