package no.mobilkamera

import java.io.BufferedOutputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket

/**
 * Enkel TCP-server for fase 0. Én mottaker om gangen.
 * Sender rå H.264 (Annex-B), så PC-en kan spille den rett med ffplay.
 *
 * Kamera og koder startes bare når noen er koblet til ([onConnected])
 * og stoppes når de kobler fra ([onDisconnected]).
 */
class StreamServer(
    private val port: Int,
    private val onConnected: (address: String) -> Unit,
    private val onDisconnected: () -> Unit,
) {
    private var serverSocket: ServerSocket? = null
    @Volatile private var client: Socket? = null
    @Volatile private var out: OutputStream? = null
    @Volatile private var running = false

    fun start() {
        running = true
        Thread({ acceptLoop() }, "mobilkamera-server").apply { isDaemon = true }.start()
    }

    private fun acceptLoop() {
        try {
            val server = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(port))
            }
            serverSocket = server
            while (running) {
                val socket = server.accept()
                if (client != null) {
                    // Opptatt: bare én mottaker i fase 0.
                    socket.close()
                    continue
                }
                socket.tcpNoDelay = true
                socket.sendBufferSize = 512 * 1024
                client = socket
                out = BufferedOutputStream(socket.getOutputStream(), 256 * 1024)
                onConnected(socket.inetAddress.hostAddress ?: "?")
                // Les til mottakeren lukker forbindelsen; da stopper vi kameraet.
                Thread({ waitForClose(socket) }, "mobilkamera-reader").apply { isDaemon = true }.start()
            }
        } catch (_: Exception) {
            // Serveren ble stoppet.
        }
    }

    private fun waitForClose(socket: Socket) {
        try {
            val input = socket.getInputStream()
            val buf = ByteArray(256)
            while (input.read(buf) >= 0) { /* fase 0 bruker ikke data fra PC-en */ }
        } catch (_: Exception) {
        }
        dropClient(socket)
    }

    /** Sender ett bilde. Kalles fra koderens tråd. */
    fun send(data: ByteArray) {
        val o = out ?: return
        val socket = client ?: return
        try {
            o.write(data)
            o.flush()
        } catch (_: Exception) {
            dropClient(socket)
        }
    }

    val hasClient: Boolean get() = client != null

    @Synchronized
    private fun dropClient(socket: Socket) {
        if (client !== socket) return
        client = null
        out = null
        try { socket.close() } catch (_: Exception) {}
        onDisconnected()
    }

    fun stop() {
        running = false
        client?.let { dropClient(it) }
        try { serverSocket?.close() } catch (_: Exception) {}
    }
}
