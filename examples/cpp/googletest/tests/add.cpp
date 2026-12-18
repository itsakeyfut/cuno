#include <gtest/gtest.h>

#include "calc.hpp"

TEST(Add, AddsTwoNumbers) { EXPECT_EQ(add(1, 2), 3); }

TEST(Add, IsCommutative) { EXPECT_EQ(add(2, 5), add(5, 2)); }
