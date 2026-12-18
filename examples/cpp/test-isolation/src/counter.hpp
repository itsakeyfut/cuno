#pragma once

// Counts what it is given, in an object of its own: no state outlives it.
class Counter {
  public:
    void add(int n) { total_ += n; }
    int total() const { return total_; }

  private:
    int total_ = 0;
};
