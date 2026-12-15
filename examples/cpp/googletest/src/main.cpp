#include <gtest/gtest.h>

#include <cstdio>

namespace {

int add(int a, int b) { return a + b; }

} // namespace

TEST(Add, AddsTwoNumbers) { EXPECT_EQ(add(1, 2), 3); }

TEST(Add, IsCommutative) { EXPECT_EQ(add(2, 5), add(5, 2)); }

// GoogleTest's own report shows timings, which differ on every run: this
// one prints only the counts.
int main(int argc, char** argv) {
    testing::InitGoogleTest(&argc, argv);
    testing::TestEventListeners& listeners = testing::UnitTest::GetInstance()->listeners();
    delete listeners.Release(listeners.default_result_printer());
    const int result = RUN_ALL_TESTS();
    const testing::UnitTest* unit = testing::UnitTest::GetInstance();
    std::printf("%d of %d tests passed\n", unit->successful_test_count(), unit->total_test_count());
    return result;
}
