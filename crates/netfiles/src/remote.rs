use std::net::SocketAddr;
use std::sync::Arc;

use netfiles_client::{BlockCacheSettings, Client, HostTarget};
use netfiles_identity::NodeId;
use netfiles_net::{TlsCredentials, bind_client};
use netfiles_proto::ShareName;

use crate::catalog::{Catalog, Message};
use crate::config::{Config, NodeName};

#[derive(Debug, Clone)]
pub struct RemoteTarget {
    pub peer: NodeName,
    pub peer_id: NodeId,
    pub address: String,
    pub share: ShareName,
}

impl RemoteTarget {
    pub fn plan(
        config: &Config,
        catalog: &Catalog,
        peer_name: NodeName,
        share: ShareName,
    ) -> anyhow::Result<Self> {
        let peer = config.peer_named(&peer_name).ok_or_else(|| {
            anyhow::anyhow!(catalog.text(Message::MountUnknownPeer, &[("peer", &peer_name)]))
        })?;
        let address = peer.address.clone().ok_or_else(|| {
            anyhow::anyhow!(catalog.text(Message::MountPeerWithoutAddress, &[("peer", &peer_name)]))
        })?;
        Ok(Self {
            peer_id: peer.id,
            peer: peer_name,
            address,
            share,
        })
    }

    pub fn label(&self) -> String {
        format!("{}/{}", self.peer, self.share)
    }

    pub async fn resolve(&self, catalog: &Catalog) -> anyhow::Result<SocketAddr> {
        let unresolved = || {
            anyhow::anyhow!(catalog.text(
                Message::MountUnresolvedAddress,
                &[("address", &self.address), ("peer", &self.peer)]
            ))
        };
        tokio::net::lookup_host(self.address.as_str())
            .await
            .map_err(|_| unresolved())?
            .next()
            .ok_or_else(unresolved)
    }

    pub async fn connect(
        &self,
        catalog: &Catalog,
        credentials: Arc<TlsCredentials>,
        cache: Option<BlockCacheSettings>,
    ) -> anyhow::Result<(Client, SocketAddr)> {
        let address = self.resolve(catalog).await?;
        let target = HostTarget {
            endpoint: bind_client(address)?,
            credentials,
            host: self.peer_id,
            address,
            share: self.share.clone(),
        };
        Ok((Client::connect(target, cache).await?, address))
    }
}
