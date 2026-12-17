package limit

import (
	"sync"
	"time"
)

// Store counts each key's requests per window.
type Store interface {
	Get(key string, window time.Time) int
	Set(key string, window time.Time, count int)
	Delete(key string)
}

// Limiter allows Limit requests per Window per key.
type Limiter struct {
	Limit  int
	Window time.Duration
	Now    func() time.Time

	mu    sync.Mutex
	store Store
}

// New returns a limiter that keeps its counts in s.
func New(n int, w time.Duration, s Store) *Limiter {
	return &Limiter{Limit: n, Window: w,
		store: s, Now: time.Now}
}

// RetryAfter is how long until key's window resets.
func (l *Limiter) RetryAfter(k string) time.Duration {
	start := l.Now().Truncate(l.Window)
	return start.Add(l.Window).Sub(l.Now())
}

// Allow reports whether key may make a request now.
func (l *Limiter) Allow(key string) bool {
	l.mu.Lock()
	defer l.mu.Unlock()

	start := l.Now().Truncate(l.Window)
	count := l.store.Get(key, start)
	if count >= l.Limit {
		return false
	}
	l.store.Set(key, start, count+1)
	return true
}

// Reset forgets every request key made.
func (l *Limiter) Reset(key string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.store.Delete(key)
}
