package store

import (
	"sync"
	"time"
)

type slot struct {
	key    string
	window time.Time
}

// Memory keeps the counts in this process's memory.
type Memory struct {
	mu     sync.Mutex
	counts map[slot]int
}

func NewMemory() *Memory {
	return &Memory{counts: make(map[slot]int)}
}

func (s *Memory) Get(key string, window time.Time) int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.counts[slot{key, window}]
}

func (s *Memory) Set(key string, window time.Time, count int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.counts[slot{key, window}] = count
}

func (s *Memory) Delete(key string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for k := range s.counts {
		if k.key == key {
			delete(s.counts, k)
		}
	}
}

// Sweep forgets, at every tick, the windows that began over an
// hour before it, until stop is closed. A sliding window reads the
// one before the current, so nothing newer may go.
func (s *Memory) Sweep(every time.Duration, stop <-chan struct{}) {
	t := time.NewTicker(every)
	defer t.Stop()
	for {
		select {
		case <-stop:
			return
		case now := <-t.C:
			s.forgetBefore(now.Add(-time.Hour))
		}
	}
}

// forgetBefore drops the windows that began before t.
func (s *Memory) forgetBefore(t time.Time) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for k := range s.counts {
		if k.window.Before(t) {
			delete(s.counts, k)
		}
	}
}
