#pragma once

#include <cstddef>
#include <vector>

// A fixed-size ring of the last values pushed.
class Ring {
  public:
    explicit Ring(std::size_t size);
    void push(int value);
    int sum() const;

  private:
    std::vector<int> values_;
    std::size_t next_ = 0;
};
